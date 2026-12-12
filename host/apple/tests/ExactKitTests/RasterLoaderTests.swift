#if os(macOS)
import AppKit
import ImageIO
import XCTest
import Darwin
import CExact
@testable import ExactKit
@testable import ExactImages

final class RasterLoaderTests: XCTestCase {
    func testScreenSizedPicturesUseTheSessionBudget() throws {
        for fit in ["fill", "cover"] {
            for (width, height, decodedWidth, decodedHeight) in [
                (1179, 1179, 1179, 1179), (1179, 1572, 1179, 1572), (1080, 1350, 1080, 1350),
                (1320, 2868, 2151, 2868), (2064, 2752, 2064, 2752), (2880, 1800, 2702, 3602),
            ] {
                try autoreleasepool {
                    let (root, resolver, presenter, node, loader, window) = try fixture()
                    defer {
                        loader.shutdown(); node.raster = nil; window.close()
                        try? FileManager.default.removeItem(at: root)
                        withExtendedLifetime(presenter) {}
                    }
                    loader.fit(size: CGSize(width: 4096, height: 4096), scale: 1)
                    let sourceWidth = width == height ? 2048 : width == 1080 ? 1080 : 3024
                    let sourceHeight = width == height ? 2048 : width == 1080 ? 1350 : 4032
                    try png(root, "photo.png", width: sourceWidth, height: sourceHeight, identity: 1)
                    let scale = window.backingScaleFactor
                    node.frame = CGRect(x: 0, y: 0, width: CGFloat(width) / scale, height: CGFloat(height) / scale)
                    node.style["object_fit"] = .string(fit); node.loadGeneration = 1
                    XCTAssertTrue(loader.load(node, source: "photo.png", resolver: resolver))
                    settle { node.raster != nil || self.images(loader).first?["failure"] as? String != "" }
                    let image = try XCTUnwrap(node.raster?.image.image)
                    // Adopted thumbnails keep ImageIO's 1-pixel rounding on the shorter axis.
                    XCTAssertTrue((decodedWidth - 1...decodedWidth).contains(image.width), "\(width)×\(height), \(fit): got \(image.width) vs \(decodedWidth)")
                    XCTAssertEqual(image.height, decodedHeight, "\(width)×\(height), \(fit)")
                    XCTAssertEqual(images(loader).first?["admittedPixel"] as? Int, max(decodedWidth, decodedHeight), "\(width)×\(height), \(fit)")
                    if width == 2880 {
                        // Filling this wide box from a portrait needs more
                        // than 192 MiB; one more pixel must exceed the budget.
                        let metadata = try RasterMetadata.validated(width: sourceWidth, height: sourceHeight,
                            orientation: 1, encodedBytes: 100, headerBytes: 100)
                        let larger = try RasterDecodePlan(metadata: metadata, maxPixel: decodedHeight + 1)
                        XCTAssertGreaterThan(larger.peakBytes, Int(loader.budget))
                    }
                    XCTAssertLessThanOrEqual(exact_raster_stats(loader.id).peak_bytes, loader.budget)
                }
            }
        }
    }

    func testPublishedFilesReplaceAnImagesPixels() throws {
        let (root, resolver, presenter, node, loader, window) = try fixture()
        defer {
            loader.shutdown(); node.raster = nil; window.close()
            try? FileManager.default.removeItem(at: root)
            withExtendedLifetime(presenter) {}
        }
        node.frame = CGRect(x: 0, y: 0, width: 32, height: 32); node.loadGeneration = 1
        try png(root, "still.png", width: 32, height: 32, identity: 1)
        XCTAssertTrue(loader.load(node, source: "still.png", resolver: resolver))
        settle { node.raster != nil }
        let first = try XCTUnwrap(node.raster?.image.image)
        try png(root, "still.png", width: 32, height: 32, identity: 2)
        loader.pictureChanged("still.png")
        settle { node.raster?.image.image !== first }
        let next = try XCTUnwrap(node.raster?.image.image)
        XCTAssertNotEqual(first.dataProvider?.data as Data?, next.dataProvider?.data as Data?)
    }

    func testAResolutionReductionKeepsTheLargestSizeTheBudgetHolds() throws {
        let (root, resolver, presenter, node, loader, window) = try fixture()
        defer {
            loader.shutdown(); node.raster = nil; window.close()
            try? FileManager.default.removeItem(at: root)
            withExtendedLifetime(presenter) {}
        }
        try png(root, "photo.png", width: 1080, height: 1350, identity: 1)
        let scale = window.backingScaleFactor
        node.frame = CGRect(x: 0, y: 0, width: 1080 / scale, height: 1350 / scale); node.loadGeneration = 1
        XCTAssertTrue(loader.load(node, source: "photo.png", resolver: resolver))
        settle { node.raster != nil }
        // Adopted thumbnails keep ImageIO's 1-pixel rounding on the shorter axis.
        XCTAssertTrue((1078...1079).contains(try XCTUnwrap(node.raster?.image.image.width)))
        XCTAssertEqual(node.raster?.image.image.height, 1348)
        XCTAssertEqual(images(loader).first?["admittedPixel"] as? Int, 1348)
        XCTAssertEqual(images(loader).first?["resolutionFallback"] as? String, "budget")
        XCTAssertLessThanOrEqual(exact_raster_stats(loader.id).peak_bytes, loader.budget)
    }

    func testQueueFullRequestAdmissionRemainsRetryable() {
        XCTAssertTrue(RasterLoader.transientRequestRefusal(8))
        for permanent in [1, 2, 6, 7, 9, 12, 15] {
            XCTAssertFalse(RasterLoader.transientRequestRefusal(UInt64(permanent)))
        }
    }
    func testQueueFullInterestSurvivesAndPaintsOnNextWorkerWake() throws {
        let (root, resolver, presenter, seed, loader, window) = try fixture()
        let node = NodeView(id: 2, kind: "image", presenter: presenter)
        defer {
            loader.testRequest = nil; loader.shutdown(); seed.raster = nil; node.raster = nil; window.close()
            try? FileManager.default.removeItem(at: root)
        }
        try png(root, "queue.png", width: 256, height: 256, identity: 4)
        seed.frame = CGRect(x: 0, y: 0, width: 32, height: 32); seed.loadGeneration = 1
        XCTAssertTrue(loader.load(seed, source: "queue.png", resolver: resolver))
        settle { seed.raster != nil }

        node.frame = CGRect(x: 0, y: 0, width: 64, height: 64); node.loadGeneration = 1
        presenter.views[node.id] = node; presenter.viewport.addSubview(node)
        var refused = false
        loader.testRequest = { [unowned loader] demand in
            if !refused { refused = true; return (0, 8) }
            return (exact_raster_request(loader.id, demand), nil)
        }
        XCTAssertTrue(loader.load(node, source: "queue.png", resolver: resolver))
        settle { refused }
        XCTAssertNil(node.raster)
        XCTAssertEqual(loader.loadingOnScreen, 1)
        XCTAssertEqual(loader.diagnostics["deferred"] as? Int, 1)

        // A real worker completion calls the same pass. The original interest
        // must submit again and paint without a prop, resize or reload event.
        loader.reconcile()
        settle { node.raster != nil }
        XCTAssertEqual(loader.loadingOnScreen, 0)
        XCTAssertEqual(loader.diagnostics["deferred"] as? Int, 0)
    }
    /// An eager page with more pictures than the core's queue holds paints
    /// them all with no scroll, resize or reload: a pass that takes a picture
    /// asks again for the ones the full queue refused, whether or not another
    /// decode lands after it.
    func testMoreImagesThanTheQueueHoldsAllPaintWithoutAScroll() throws {
        let (root, resolver, presenter, first, loader, window) = try fixture()
        var nodes = [first]
        defer {
            loader.testRequest = nil; loader.shutdown(); nodes.forEach { $0.raster = nil }; window.close()
            try? FileManager.default.removeItem(at: root)
        }
        // Refused until every picture's metadata is in: then one pass asks
        // for all twelve at once, against a queue of three over the core's.
        loader.testRequest = { _ in (0, 8) }
        for index in 0..<12 {
            let node: NodeView
            if index == 0 { node = first } else {
                node = NodeView(id: UInt32(index + 1), kind: "image", presenter: presenter)
                nodes.append(node); presenter.views[node.id] = node; presenter.viewport.addSubview(node)
            }
            try png(root, "rail-\(index).png", width: 32, height: 24, identity: index)
            node.frame = NSRect(x: CGFloat(index % 6) * 40, y: CGFloat(index / 6) * 30, width: 32, height: 24); node.loadGeneration = 1
            XCTAssertTrue(loader.load(node, source: "rail-\(index).png", resolver: resolver))
        }
        settle { loader.diagnostics["deferred"] as? Int == 12 }
        XCTAssertTrue(nodes.allSatisfy { $0.raster == nil })
        var refusals = 0
        loader.testRequest = { [unowned loader] demand in
            guard exact_raster_stats(loader.id).pending_jobs < 3 else { refusals += 1; return (0, 8) }
            return (exact_raster_request(loader.id, demand), nil)
        }
        loader.reconcile()
        XCTAssertEqual(refusals, 9, "three admitted, the rest refused")
        settle { nodes.allSatisfy { $0.raster != nil } }
        XCTAssertEqual(loader.diagnostics["decoded"] as? Int, 12)
        XCTAssertEqual(loader.diagnostics["deferred"] as? Int, 0)
        XCTAssertEqual(loader.loadingOnScreen, 0)
    }
    /// Views off screen let go of their pictures when a view on screen waits
    /// on the budget they fill, and ask for them again when scrolled on
    /// screen, with no prop change, resize or reload.
    func testOffScreenPicturesMakeRoomForAnOnScreenOne() throws {
        let (root, resolver, presenter, node, loader, window) = try fixture()
        var away: [NodeView] = []
        defer {
            loader.shutdown(); node.raster = nil; away.forEach { $0.raster = nil }; window.close()
            try? FileManager.default.removeItem(at: root)
        }
        // A 600 × 600 decode holds 1.4 MiB and peaks at 8.5 MiB with its
        // staging: seventeen off screen hold 23.7 of the 32 MiB, and an
        // eighteenth has no room beside them.
        let side = 600 / window.backingScaleFactor
        for i in 0..<17 {
            let view = NodeView(id: UInt32(i + 2), kind: "image", presenter: presenter)
            view.frame = NSRect(x: 0, y: 10_000 + CGFloat(i) * (side + 10), width: side, height: side)
            presenter.views[view.id] = view; presenter.viewport.addSubview(view); away.append(view)
            try autoreleasepool { try png(root, "away-\(i).png", width: 600, height: 600, identity: 30 + i) }
            view.loadGeneration = 1
            XCTAssertTrue(loader.load(view, source: "away-\(i).png", resolver: resolver))
        }
        settle { away.allSatisfy { $0.raster != nil } }
        XCTAssertTrue(away.allSatisfy { $0.raster?.image.image.width == 600 })
        XCTAssertEqual(loader.diagnostics["parked"] as? Int, 0)
        try png(root, "near.png", width: 600, height: 600, identity: 50)
        node.frame = NSRect(x: 0, y: 0, width: side, height: side); node.loadGeneration = 1
        XCTAssertTrue(loader.load(node, source: "near.png", resolver: resolver))
        settle { node.raster != nil }
        XCTAssertEqual(node.raster?.image.image.width, 600, "at its size, not halved")
        let parked = away.filter { $0.raster == nil }
        XCTAssertFalse(parked.isEmpty, "pictures off screen were let go of")
        XCTAssertEqual(loader.diagnostics["parked"] as? Int, parked.count)
        XCTAssertEqual(loader.loadingOnScreen, 0)
        // Scrolled on screen, a parked view asks again and paints.
        let back = try XCTUnwrap(parked.first)
        XCTAssertFalse(loader.loading(inside: back), "a landed picture stays complete while parked off screen")
        back.frame.origin = .zero
        NotificationCenter.default.post(name: NSView.boundsDidChangeNotification, object: presenter.viewport.contentView)
        settle { back.raster != nil }
        XCTAssertEqual(back.raster?.image.image.width, 600)
        // Its room came from another picture off screen, so as many stay parked.
        XCTAssertEqual(images(loader).first { $0["view"] as? UInt32 == back.id }?["parked"] as? Bool, false)
        XCTAssertEqual(away.filter { $0.raster == nil }.count, parked.count)
        XCTAssertEqual(loader.diagnostics["parked"] as? Int, parked.count)
    }
    /// A picture parked off screen before its first outcome asks for nothing
    /// until it shows, so a fragment's alignment cannot wait on it.
    func testAPictureParkedBeforeItsFirstOutcomeIsNotLoadingInsideARoute() throws {
        let (root, resolver, presenter, node, loader, window) = try fixture()
        var shown: [NodeView] = []
        defer {
            loader.shutdown(); node.raster = nil; shown.forEach { $0.raster = nil }; window.close()
            try? FileManager.default.removeItem(at: root)
        }
        // Seventeen 600 × 600 pictures on screen hold 23.7 of the 32 MiB, and
        // an eighteenth's 8.5 MiB peak has no room beside them.
        let side = 600 / window.backingScaleFactor
        for i in 0..<17 {
            let view = NodeView(id: UInt32(i + 2), kind: "image", presenter: presenter)
            view.frame = NSRect(x: 0, y: 0, width: side, height: side)
            presenter.views[view.id] = view; presenter.viewport.addSubview(view); shown.append(view)
            try autoreleasepool { try png(root, "shown-\(i).png", width: 600, height: 600, identity: 60 + i) }
            view.loadGeneration = 1
            XCTAssertTrue(loader.load(view, source: "shown-\(i).png", resolver: resolver))
        }
        settle { shown.allSatisfy { $0.raster != nil } }
        try png(root, "away.png", width: 600, height: 600, identity: 80)
        node.frame = NSRect(x: 0, y: 10_000, width: side, height: side); node.loadGeneration = 1
        XCTAssertTrue(loader.load(node, source: "away.png", resolver: resolver))
        settle { self.images(loader).first { $0["view"] as? UInt32 == node.id }?["parked"] as? Bool == true }
        XCTAssertFalse(loader.testAnnounced.contains { $0.view == node.id }, "parked before its load or error")
        XCTAssertFalse(loader.loading(inside: node), "a parked picture is not loading")
    }
    /// A decode ImageIO declines is asked for again after a delay, loading
    /// all the while, and paints with no prop change, reload or new source.
    func testDeclinedDecodeAsksAgainAndPaints() throws {
        let (root, resolver, presenter, node, loader, window) = try fixture()
        defer { loader.shutdown(); node.raster = nil; window.close(); try? FileManager.default.removeItem(at: root); withExtendedLifetime(presenter) {} }
        try png(root, "busy.png", width: 120, height: 80, identity: 9)
        loader.testDecline(next: 2)
        node.loadGeneration = 1
        let start = Date()
        XCTAssertTrue(loader.load(node, source: "busy.png", resolver: resolver))
        settle { declines(loader) == 1 }
        XCTAssertNil(node.raster)
        XCTAssertEqual(loader.loadingOnScreen, 1, "a declined decode is still loading")
        settle { node.raster != nil }
        XCTAssertGreaterThanOrEqual(Date().timeIntervalSince(start), 0.75, "after 250 ms, then 500 ms")
        XCTAssertEqual(node.raster?.image.naturalSize, CGSize(width: 120, height: 80))
        XCTAssertEqual(declines(loader), 0)
        XCTAssertEqual(images(loader).first?["failure"] as? String, "")
        XCTAssertEqual(loader.loadingOnScreen, 0)
    }
    /// Past the last delay a declined decode is the image's failure.
    func testDecodeDeclinedPastTheLastDelayFails() throws {
        let (root, resolver, presenter, node, loader, window) = try fixture()
        defer { loader.shutdown(); node.raster = nil; window.close(); try? FileManager.default.removeItem(at: root); withExtendedLifetime(presenter) {} }
        try png(root, "busy.png", width: 120, height: 80, identity: 10)
        loader.testDecline(next: RasterLoader.declineDelays.count + 1)
        node.loadGeneration = 1
        XCTAssertTrue(loader.load(node, source: "busy.png", resolver: resolver))
        settle { images(loader).first?["failure"] as? String == "decode failed" }
        XCTAssertEqual(declines(loader), RasterLoader.declineDelays.count)
        XCTAssertNil(node.raster)
        XCTAssertEqual(loader.loadingOnScreen, 0)
    }
    /// A decode that failed for good is let go of: a second view of the same
    /// source and size decodes it again rather than taking the cached failure.
    func testAViewAfterAFailedDeclineDecodesAgain() throws {
        let (root, resolver, presenter, node, loader, window) = try fixture()
        let second = NodeView(id: 2, kind: "image", presenter: presenter)
        presenter.views[2] = second; presenter.viewport.addSubview(second)
        second.frame = node.frame
        defer { loader.shutdown(); node.raster = nil; second.raster = nil; window.close(); try? FileManager.default.removeItem(at: root); withExtendedLifetime(presenter) {} }
        try png(root, "busy.png", width: 120, height: 80, identity: 11)
        loader.testDecline(next: RasterLoader.declineDelays.count + 1)
        node.loadGeneration = 1
        XCTAssertTrue(loader.load(node, source: "busy.png", resolver: resolver))
        settle { images(loader).first { $0["view"] as? UInt32 == 1 }?["failure"] as? String == "decode failed" }
        second.loadGeneration = 1
        XCTAssertTrue(loader.load(second, source: "busy.png", resolver: resolver))
        settle { second.raster != nil }
        let view2 = images(loader).first { $0["view"] as? UInt32 == 2 }
        XCTAssertEqual(view2?["declines"] as? Int, 0)
        XCTAssertNil(node.raster, "the first view keeps its error")
    }
    private func images(_ loader: RasterLoader) -> [[String: Any]] { loader.diagnostics["images"] as? [[String: Any]] ?? [] }
    private func declines(_ loader: RasterLoader) -> Int? { images(loader).first?["declines"] as? Int }
    /// Decode concurrency scales from cores, thermal state and fast travel.
    func testFastTravelAndThermalStateScaleDecodeConcurrency() {
        XCTAssertEqual([1, 2, 4, 6, 8, 12].map(RasterWorkers.concurrency(cores:)), [2, 2, 2, 3, 4, 4])
        XCTAssertEqual(RasterWorkers.decodeLimit(cores: 8, thermal: .nominal, travelling: false), 4)
        XCTAssertEqual(RasterWorkers.decodeLimit(cores: 8, thermal: .nominal, travelling: true), 2)
        XCTAssertEqual(RasterWorkers.decodeLimit(cores: 6, thermal: .fair, travelling: false), 3)
        XCTAssertEqual(RasterWorkers.decodeLimit(cores: 6, thermal: .serious, travelling: false), 2)
        XCTAssertEqual(RasterWorkers.decodeLimit(cores: 8, thermal: .critical, travelling: false), 1)
        XCTAssertEqual(RasterWorkers.decodeLimit(cores: 2, thermal: .nominal, travelling: true), 1)
        let workers = RasterWorkers.shared, a = NSObject(), b = NSObject()
        let cores = ProcessInfo.processInfo.activeProcessorCount
        defer {
            workers.travelling(a, false); workers.travelling(b, false)
            workers.setThermalState(ProcessInfo.processInfo.thermalState)
        }
        workers.setThermalState(.nominal)
        XCTAssertFalse(workers.isTravelling)
        XCTAssertEqual(workers.activeDecodeLimit, RasterWorkers.decodeLimit(cores: cores, thermal: .nominal, travelling: false))
        workers.travelling(a, true); workers.travelling(b, true)
        XCTAssertTrue(workers.isTravelling)
        XCTAssertEqual(workers.activeDecodeLimit, RasterWorkers.decodeLimit(cores: cores, thermal: .nominal, travelling: true))
        workers.travelling(a, false)
        XCTAssertTrue(workers.isTravelling, "another list still travels")
        workers.setThermalState(.critical)
        XCTAssertEqual(workers.activeDecodeLimit, 1)
        workers.travelling(b, false)
        XCTAssertFalse(workers.isTravelling)
        XCTAssertEqual(workers.activeDecodeLimit, 1)
        workers.setThermalState(.nominal)
        XCTAssertEqual(workers.activeDecodeLimit, RasterWorkers.decodeLimit(cores: cores, thermal: .nominal, travelling: false))
    }
    /// A large WebP's size is read from its prefix (ImageIO reads WebP only
    /// whole): the Bluesky CDN's `VP8X`, and synthetic `VP8L` and `VP8 `.
    func testWebPSizeFromItsHeader() throws {
        let vp8x: [UInt8] = [82, 73, 70, 70, 92, 196, 4, 0, 87, 69, 66, 80, 86, 80, 56, 88, 10, 0, 0, 0, 8, 0, 0, 0, 237, 2, 0, 231, 3, 0, 86, 80]
        XCTAssertTrue(webpSize(Data(vp8x))! == (750, 1000))
        var vp8l: [UInt8] = [82, 73, 70, 70, 0, 0, 0, 0, 87, 69, 66, 80, 86, 80, 56, 76, 0, 0, 0, 0, 0x2f]
        let bits = UInt32(99) | UInt32(49) << 14
        vp8l += [UInt8(bits & 0xff), UInt8(bits >> 8 & 0xff), UInt8(bits >> 16 & 0xff), UInt8(bits >> 24 & 0xff)] + [UInt8](repeating: 0, count: 7)
        XCTAssertTrue(webpSize(Data(vp8l))! == (100, 50))
        let vp8: [UInt8] = [82, 73, 70, 70, 0, 0, 0, 0, 87, 69, 66, 80, 86, 80, 56, 32, 0, 0, 0, 0, 0, 0, 0, 0x9d, 0x01, 0x2a, 0x80, 0x02, 0xe0, 0x01, 0, 0]
        XCTAssertTrue(webpSize(Data(vp8))! == (640, 480))
        XCTAssertNil(webpSize(Data([UInt8](repeating: 0, count: 32))))
        let metadata = try RasterMetadata.read(prefix: Data(vp8x), encodedBytes: 312_420)
        XCTAssertEqual(metadata.naturalSize, CGSize(width: 750, height: 1000))
    }

    func testHTTPImagesReuseFreshBytesRespectNoStoreAndRevalidate() throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: false)
        defer { try? FileManager.default.removeItem(at: root) }
        try png(root, "image.png", width: 24, height: 32, identity: 4)
        let bytes = try Data(contentsOf: root.appendingPathComponent("image.png"))
        let server = try CachingRasterHTTP(body: bytes)
        defer { server.stop() }
        let resolver = AssetResolver(root: root)
        for path in ["fresh", "no-store", "revalidate"] {
            // Each open creates a new URLSession and drops the prior input.
            for _ in 0..<2 {
                let input = try RasterInput.open("http://127.0.0.1:\(server.port)/\(path)", resolver: resolver)
                XCTAssertEqual(try input.bytes(), bytes)
                XCTAssertEqual(try input.metadata().naturalSize, CGSize(width: 24, height: 32))
            }
        }
        XCTAssertEqual(server.requests.filter { $0.hasPrefix("GET /fresh ") }.count, 1)
        XCTAssertEqual(server.requests.filter { $0.hasPrefix("GET /no-store ") }.count, 2)
        let revalidated = server.requests.filter { $0.hasPrefix("GET /revalidate ") }
        XCTAssertEqual(revalidated.count, 2)
        XCTAssertTrue(revalidated.last?.lowercased().contains("if-none-match: \"raster-v1\"") == true)
    }

    func testADownloadHeaderIsReadOnceAcrossDecodeSizes() throws {
        let (root, resolver, presenter, node, loader, window) = try fixture()
        defer {
            loader.shutdown()
            node.raster = nil
            window.close()
            try? FileManager.default.removeItem(at: root)
            withExtendedLifetime(presenter) {}
        }
        try png(root, "image.png", width: 96, height: 64, identity: 7)
        let server = try CachingRasterHTTP(body: Data(contentsOf: root.appendingPathComponent("image.png")))
        defer { server.stop() }
        let reads = RasterMetadata.testHeaderReads
        node.loadGeneration = 1
        loader.load(node, source: "http://127.0.0.1:\(server.port)/image?\(UUID())", resolver: resolver)
        settle { node.raster != nil }
        XCTAssertEqual(RasterMetadata.testHeaderReads - reads, 1)
        XCTAssertEqual(loader.testAnnounced.map(\.failure), [nil])
        XCTAssertEqual(node.raster?.image.naturalSize, CGSize(width: 96, height: 64))
        node.frame.size = CGSize(width: 10, height: 5)
        loader.resized(node)
        settle { loader.diagnostics["decoded"] as? Int == 2 }
        XCTAssertEqual(RasterMetadata.testHeaderReads - reads, 1)
        XCTAssertEqual(server.requests.count, 1)
        XCTAssertEqual(loader.testAnnounced.map(\.failure), [nil])
        XCTAssertEqual(node.raster?.image.naturalSize, CGSize(width: 96, height: 64))
    }

    func testRetainedHTTPPicturesIgnoreFreshnessWithinTheDocument() throws {
        for path in ["fresh", "no-store", "revalidate"] {
            let (root, resolver, presenter, node, loader, window) = try fixture()
            defer {
                loader.shutdown(); node.raster = nil; window.close()
                try? FileManager.default.removeItem(at: root)
                withExtendedLifetime(presenter) {}
            }
            try png(root, "image.png", width: 128, height: 64, identity: 20)
            let server = try CachingRasterHTTP(body: Data(contentsOf: root.appendingPathComponent("image.png")))
            defer { server.stop() }
            let name = "http://127.0.0.1:\(server.port)/\(path)?\(UUID())"
            node.frame.size = CGSize(width: 24 / window.backingScaleFactor, height: 12 / window.backingScaleFactor)
            var natural = CGSize.zero
            presenter.onIntrinsic = { natural = $0.last?.1 ?? .zero }
            let reads = RasterMetadata.testHeaderReads
            func show(_ generation: Int) {
                node.loadGeneration = generation
                XCTAssertTrue(loader.load(node, source: name, resolver: resolver))
                settle { loader.testAnnounced.count == generation }
            }
            func pop(rest: Bool = true) {
                loader.cancel(node.id); node.raster = nil
                if rest { loader.trimCold() }
            }
            func checkRetained(_ picture: ObjectIdentifier, _ pixels: Data) throws {
                XCTAssertEqual(ObjectIdentifier(try XCTUnwrap(node.raster?.image)), picture)
                XCTAssertEqual(try XCTUnwrap(node.raster?.image.image.dataProvider?.data) as Data, pixels)
                XCTAssertEqual(node.raster?.image.naturalSize, CGSize(width: 128, height: 64))
                XCTAssertEqual(natural, CGSize(width: 128, height: 64))
                XCTAssertEqual(loader.diagnostics["decoded"] as? Int, 1)
                XCTAssertEqual(loader.diagnostics["metadataReads"] as? Int, 1)
                XCTAssertEqual(RasterMetadata.testHeaderReads - reads, 1)
                XCTAssertEqual(server.requests.count, 1)
                XCTAssertTrue(loader.testAnnounced.allSatisfy { $0.failure == nil })
            }
            show(1)
            let picture = ObjectIdentifier(try XCTUnwrap(node.raster?.image))
            let pixels = try XCTUnwrap(node.raster?.image.image.dataProvider?.data) as Data
            pop(rest: false)
            try png(root, "new.png", width: 256, height: 128, identity: 220)
            server.replace(try Data(contentsOf: root.appendingPathComponent("new.png")))
            show(2)
            try checkRetained(picture, pixels)
            pop()
            show(3)
            try checkRetained(picture, pixels)
            pop()
            server.replace(Data("not an image".utf8))
            show(4)
            try checkRetained(picture, pixels)

            loader.cancel(node.id); node.raster = nil
            node.loadGeneration = 5
            XCTAssertTrue(loader.load(node, source: name + "-new", resolver: resolver))
            settle { loader.testAnnounced.count == 5 }
            XCTAssertNil(node.raster)
            XCTAssertNotNil(loader.testAnnounced.last?.failure)
            XCTAssertEqual(loader.diagnostics["decoded"] as? Int, 1)
            XCTAssertEqual(loader.diagnostics["metadataReads"] as? Int, 2)
            XCTAssertEqual(RasterMetadata.testHeaderReads - reads, 2)
            XCTAssertEqual(server.requests.count, 2)
        }
    }

    func testRestRetiresForgottenFilesBeforeTrimmingReusablePictures() throws {
        for name in ["picture.png", "app:/data/picture.png"] {
            let (root, resolver, presenter, node, loader, window) = try fixture()
            defer {
                loader.shutdown(); node.raster = nil; window.close()
                AppFiles.learn(["roots": [String: String]()])
                try? FileManager.default.removeItem(at: root)
                withExtendedLifetime(presenter) {}
            }
            AppFiles.learn(["roots": ["data": root.path]])
            try png(root, "picture.png", width: 64, height: 48, identity: 20)
            let spool = "data:image/png;base64," + (try Data(contentsOf: root.appendingPathComponent("picture.png"))).base64EncodedString()
            node.loadGeneration = 1
            XCTAssertTrue(loader.load(node, source: spool, resolver: resolver))
            settle { node.raster != nil }
            let picture = ObjectIdentifier(try XCTUnwrap(node.raster?.image))
            let bytes = exact_raster_stats(loader.id).pinned_bytes
            loader.cancel(node.id); node.raster = nil
            node.loadGeneration = 2
            XCTAssertTrue(loader.load(node, source: name, resolver: resolver))
            settle { node.raster != nil }
            loader.cancel(node.id); node.raster = nil
            XCTAssertEqual(exact_raster_stats(loader.id).cold_entries, 2)
            loader.trimCold(keeping: bytes)
            XCTAssertEqual(exact_raster_stats(loader.id).cold_entries, 1)
            XCTAssertEqual(exact_raster_stats(loader.id).cold_bytes, bytes)
            node.loadGeneration = 3
            XCTAssertTrue(loader.load(node, source: spool, resolver: resolver))
            settle { node.raster != nil }
            XCTAssertEqual(ObjectIdentifier(try XCTUnwrap(node.raster?.image)), picture)
            XCTAssertEqual(loader.diagnostics["decoded"] as? Int, 2)
            XCTAssertEqual(loader.testAnnounced.map(\.failure), [nil, nil, nil])
        }
    }

    func testRestRereadsAReplacedFileAtTheSameDecodeSize() throws {
        for name in ["picture.png", "app:/data/picture.png"] {
            let (root, resolver, presenter, node, loader, window) = try fixture()
            let again = NodeView(id: 2, kind: "image", presenter: presenter)
            defer {
                loader.shutdown(); node.raster = nil; again.raster = nil; window.close()
                AppFiles.learn(["roots": [String: String]()])
                try? FileManager.default.removeItem(at: root)
                withExtendedLifetime(presenter) {}
            }
            AppFiles.learn(["roots": ["data": root.path]])
            try png(root, "picture.png", width: 128, height: 64, identity: 20)
            let frame = CGRect(x: 0, y: 0, width: 24 / window.backingScaleFactor, height: 12 / window.backingScaleFactor)
            node.frame = frame; node.loadGeneration = 1
            var natural = CGSize.zero
            presenter.onIntrinsic = { natural = $0.last?.1 ?? .zero }
            let reads = RasterMetadata.testHeaderReads
            XCTAssertTrue(loader.load(node, source: name, resolver: resolver))
            settle { node.raster != nil }
            let pixels = try XCTUnwrap(node.raster?.image.image.dataProvider?.data) as Data
            XCTAssertEqual(node.raster?.image.image.width, 64)
            XCTAssertEqual(natural, CGSize(width: 128, height: 64))
            XCTAssertEqual(RasterMetadata.testHeaderReads - reads, 2)
            loader.cancel(node.id); node.raster = nil
            node.removeFromSuperview(); presenter.views.removeValue(forKey: node.id)
            loader.trimCold()

            try png(root, "replacement.png", width: 256, height: 128, identity: 220)
            try Data(contentsOf: root.appendingPathComponent("replacement.png"))
                .write(to: root.appendingPathComponent("picture.png"), options: .atomic)
            presenter.views[again.id] = again; presenter.viewport.addSubview(again)
            again.frame = frame; again.loadGeneration = 2
            XCTAssertTrue(loader.load(again, source: name, resolver: resolver))
            settle { again.raster != nil }
            XCTAssertEqual(again.raster?.image.image.width, 64)
            XCTAssertEqual(again.raster?.image.image.height, 32)
            XCTAssertEqual(again.raster?.image.naturalSize, CGSize(width: 256, height: 128))
            XCTAssertEqual(natural, CGSize(width: 256, height: 128))
            XCTAssertNotEqual(try XCTUnwrap(again.raster?.image.image.dataProvider?.data) as Data, pixels)
            XCTAssertEqual(loader.diagnostics["metadataReads"] as? Int, 2)
            XCTAssertEqual(loader.diagnostics["decoded"] as? Int, 2)
            XCTAssertEqual(RasterMetadata.testHeaderReads - reads, 4)
            XCTAssertEqual(loader.testAnnounced.map(\.failure), [nil, nil])
        }
    }

    func testRestDropsAColdFileSizeWhileAnotherSizeIsLive() throws {
        for name in ["picture.png", "app:/data/picture.png"] {
            let (root, resolver, presenter, node, loader, window) = try fixture()
            let live = NodeView(id: 2, kind: "image", presenter: presenter)
            defer {
                loader.shutdown(); node.raster = nil; live.raster = nil; window.close()
                AppFiles.learn(["roots": [String: String]()])
                try? FileManager.default.removeItem(at: root)
                withExtendedLifetime(presenter) {}
            }
            AppFiles.learn(["roots": ["data": root.path]])
            try png(root, "picture.png", width: 128, height: 64, identity: 20)
            node.frame.size = CGSize(width: 24 / window.backingScaleFactor, height: 12 / window.backingScaleFactor)
            node.loadGeneration = 1
            XCTAssertTrue(loader.load(node, source: name, resolver: resolver))
            settle { node.raster != nil }
            let pixels = try XCTUnwrap(node.raster?.image.image.dataProvider?.data) as Data
            XCTAssertEqual(node.raster?.image.image.width, 64)

            presenter.views[live.id] = live; presenter.viewport.addSubview(live)
            live.frame.size = CGSize(width: 128 / window.backingScaleFactor, height: 64 / window.backingScaleFactor)
            live.loadGeneration = 1
            XCTAssertTrue(loader.load(live, source: name, resolver: resolver))
            settle { live.raster != nil }
            let livePicture = ObjectIdentifier(try XCTUnwrap(live.raster?.image))
            let livePixels = try XCTUnwrap(live.raster?.image.image.dataProvider?.data) as Data
            XCTAssertEqual(live.raster?.image.image.width, 128)
            loader.cancel(node.id); node.raster = nil
            let before = exact_raster_stats(loader.id)
            XCTAssertEqual(before.cold_entries, 1)
            XCTAssertEqual(before.subscribers, 1)
            loader.trimCold()
            let after = exact_raster_stats(loader.id)
            XCTAssertEqual(after.cold_entries, 0)
            XCTAssertEqual(after.evicted - before.evicted, 1)
            XCTAssertEqual(after.subscribers, before.subscribers)
            XCTAssertEqual(after.pinned_bytes, before.pinned_bytes)
            XCTAssertEqual(loader.diagnostics["decoded"] as? Int, 2)

            try png(root, "replacement.png", width: 128, height: 64, identity: 220)
            try Data(contentsOf: root.appendingPathComponent("replacement.png"))
                .write(to: root.appendingPathComponent("picture.png"), options: .atomic)
            let reads = RasterMetadata.testHeaderReads
            node.loadGeneration = 2
            XCTAssertTrue(loader.load(node, source: name, resolver: resolver))
            settle { node.raster != nil }
            XCTAssertEqual(node.raster?.image.image.width, 64)
            XCTAssertEqual(node.raster?.image.naturalSize, CGSize(width: 128, height: 64))
            XCTAssertNotEqual(try XCTUnwrap(node.raster?.image.image.dataProvider?.data) as Data, pixels)
            XCTAssertEqual(loader.diagnostics["decoded"] as? Int, 3)
            // Replacing an `app:/` file changes its file stamp (`AppFileStamp`),
            // so `acquire` allocates a new source (1 inspection + 1 decode recheck);
            // a dev resolver file reuses `live`'s source (1 decode recheck only).
            let isAppFile = name.hasPrefix("app:/")
            XCTAssertEqual(loader.diagnostics["metadataReads"] as? Int, isAppFile ? 2 : 1, name)
            XCTAssertEqual(RasterMetadata.testHeaderReads - reads, isAppFile ? 2 : 1, name)
            XCTAssertEqual(ObjectIdentifier(try XCTUnwrap(live.raster?.image)), livePicture)
            XCTAssertEqual(try XCTUnwrap(live.raster?.image.image.dataProvider?.data) as Data, livePixels)
            XCTAssertEqual(loader.testAnnounced.map(\.failure), [nil, nil, nil])
        }
    }

    func testAMalformedDownloadAnnouncesOnlyItsError() throws {
        for text in ["not an image", "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"16\" height=\"8\"><g></svg>"] {
            let (root, resolver, presenter, node, loader, window) = try fixture()
            defer {
                loader.shutdown()
                node.raster = nil
                window.close()
                try? FileManager.default.removeItem(at: root)
                withExtendedLifetime(presenter) {}
            }
            let server = try CachingRasterHTTP(body: Data(text.utf8))
            defer { server.stop() }
            node.loadGeneration = 1
            loader.load(node, source: "http://127.0.0.1:\(server.port)/broken?\(UUID())", resolver: resolver)
            settle { !loader.testAnnounced.isEmpty }
            XCTAssertNil(node.raster)
            XCTAssertEqual(loader.testAnnounced.count, 1)
            XCTAssertNotNil(loader.testAnnounced.first?.failure)
            XCTAssertEqual(server.requests.count, 1)
        }
    }

    /// A stored image that is stale within its `stale-while-revalidate`
    /// window is shown at once and refreshed behind, once while a refresh
    /// is in flight (RFC 5861); `must-revalidate` waits on the network.
    func testHTTPImagesShowStaleWhileRevalidating() throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: false)
        defer { try? FileManager.default.removeItem(at: root) }
        try png(root, "image.png", width: 24, height: 32, identity: 4)
        let bytes = try Data(contentsOf: root.appendingPathComponent("image.png"))
        let server = try CachingRasterHTTP(body: bytes)
        defer { server.stop() }
        let resolver = AssetResolver(root: root)
        // A path of its own each run: the response cache outlives the test
        let run = UUID().uuidString
        func open(_ path: String) throws -> TimeInterval {
            let start = Date()
            let input = try RasterInput.open("http://127.0.0.1:\(server.port)/\(path)?\(run)", resolver: resolver)
            XCTAssertEqual(try input.bytes(), bytes)
            return Date().timeIntervalSince(start)
        }
        func requests(_ path: String) -> [String] { server.requests.filter { $0.hasPrefix("GET /\(path)?\(run) ") } }
        _ = try open("swr")
        Thread.sleep(forTimeInterval: 1.1) // past max-age=0 by the Date header's whole seconds
        XCTAssertLessThan(try open("swr"), 1, "shown from the store, not after the held refresh")
        XCTAssertLessThan(try open("swr"), 1)
        let deadline = Date().addingTimeInterval(5)
        while requests("swr").count < 2, Date() < deadline { Thread.sleep(forTimeInterval: 0.05) }
        server.refresh.signal()
        Thread.sleep(forTimeInterval: 0.5) // a second refresh, had one started, would follow the first
        XCTAssertEqual(requests("swr").count, 2, "one refresh while one is in flight")
        XCTAssertTrue(requests("swr").last?.lowercased().contains("if-none-match: \"raster-v1\"") == true)
        for path in ["swr-must", "swr-vary", "swr-old"] { _ = try open(path) }
        Thread.sleep(forTimeInterval: 1.1)
        XCTAssertGreaterThan(try open("swr-must"), 1.4, "must-revalidate waits on the network")
        XCTAssertGreaterThan(try open("swr-vary"), 1.4, "a lookup without request headers cannot match a Vary")
        XCTAssertGreaterThan(try open("swr-old"), 1.4, "an Age past the window waits")
        // Sent 30 s after its origin's Date with Age 30: 31 s old, inside a
        // 40 s window (the two bounds overlap; they do not add)
        _ = try open("swr-aged")
        Thread.sleep(forTimeInterval: 1.1)
        XCTAssertLessThan(try open("swr-aged"), 1, "within the window by the larger of Date and Age")
        // Age 30 from a Date only 20 s back, in a 31 s window: two seconds
        // after it arrived it is 32 s old, past the window
        _ = try open("swr-skew")
        Thread.sleep(forTimeInterval: 2)
        XCTAssertGreaterThan(try open("swr-skew"), 1.4, "the time since it arrived adds to its Age")
        Thread.sleep(forTimeInterval: 0.1)
        XCTAssertGreaterThan(try open("swr-skew"), 1.4, "and so does the 1.5 s its last response took")
        // An hour-old asctime Date, which is not read: its age is unknown
        _ = try open("swr-asctime")
        Thread.sleep(forTimeInterval: 1.1)
        XCTAssertGreaterThan(try open("swr-asctime"), 1.4, "a Date it cannot read is never young")
    }
    /// A `data:` source opens as a page's `<img>` takes it, to its bound
    /// (LLP 1011 §2): base64, forgiving whitespace and escapes, or percent-encoded.
    func testDataURLsOpenWithinTheirBound() throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: false)
        defer { try? FileManager.default.removeItem(at: root) }
        try png(root, "image.png", width: 24, height: 32, identity: 5)
        let bytes = try Data(contentsOf: root.appendingPathComponent("image.png"))
        let resolver = AssetResolver(root: root)
        let input = try RasterInput.open("data:image/png;base64,\(bytes.base64EncodedString(options: .lineLength64Characters))", resolver: resolver)
        XCTAssertEqual(try input.bytes(), bytes)
        XCTAssertEqual(try input.metadata().naturalSize, CGSize(width: 24, height: 32))
        XCTAssertEqual(RasterInput.dataURL("data:;base64,aGk%3D"), Data("hi".utf8))
        XCTAssertEqual(RasterInput.dataURL("data:image/svg+xml,%3Csvg%3E <"), Data("<svg> <".utf8))
        XCTAssertNil(RasterInput.dataURL("data:image/png;base64"))
        let over = "data:," + String(repeating: "a", count: RasterInput.dataLimit)
        XCTAssertThrowsError(try RasterInput.open(over, resolver: resolver))
    }
    private func png(_ root: URL, _ name: String, width: Int, height: Int, identity: Int) throws {
        let context = try XCTUnwrap(CGContext(data: nil, width: width, height: height, bitsPerComponent: 8,
            bytesPerRow: width * 4, space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        context.setFillColor(CGColor(colorSpace: CGColorSpace(name: CGColorSpace.sRGB)!,
            components: [CGFloat(identity & 255) / 255, CGFloat((identity >> 8) & 255) / 255, 0.5, 1])!)
        context.fill(CGRect(x: 0, y: 0, width: width, height: height))
        let image = try XCTUnwrap(context.makeImage())
        let destination = try XCTUnwrap(CGImageDestinationCreateWithURL(root.appendingPathComponent(name) as CFURL, "public.png" as CFString, 1, nil))
        CGImageDestinationAddImage(destination, image, nil)
        XCTAssertTrue(CGImageDestinationFinalize(destination))
    }
    /// Runs the main run loop until the event `predicate` names has happened,
    /// however long a loaded machine takes to decode; `hang` only stops a
    /// test whose event can never come.
    private func settle(file: StaticString = #file, line: UInt = #line, _ predicate: () -> Bool) {
        let hang = Date(timeIntervalSinceNow: 300)
        while !predicate() && Date() < hang { RunLoop.main.run(mode: .default, before: Date(timeIntervalSinceNow: 0.01)) }
        XCTAssertTrue(predicate(), file: file, line: line)
    }
    private func fixture(sourceLimit: Int = 1152, metadataLimit: Int = 64) throws -> (URL, AssetResolver, Presenter, NodeView, RasterLoader, NSWindow) {
        _ = NSApplication.shared
        let root = URL(fileURLWithPath: NSTemporaryDirectory()).appendingPathComponent("exact-raster-test-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: false)
        let presenter = Presenter()
        let node = NodeView(id: 1, kind: "image", presenter: presenter)
        presenter.views[1] = node
        node.frame = NSRect(x: 0, y: 0, width: 100, height: 50)
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 320, height: 200), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = presenter.viewport; presenter.viewport.addSubview(node)
        // The core's minimum budget, which these pressures are sized for.
        return (root, AssetResolver(root: root), presenter, node,
                RasterLoader(budget: 32 * 1024 * 1024, sourceLimit: sourceLimit, metadataLimit: metadataLimit), window)
    }
    func testCreationStartsBeforePresenterRegistersView() throws {
        let (root, resolver, presenter, node, loader, window) = try fixture()
        defer { loader.shutdown(); node.raster = nil; window.close(); try? FileManager.default.removeItem(at: root) }
        try png(root, "created.png", width: 120, height: 80, identity: 7)
        presenter.views.removeValue(forKey: node.id)
        node.loadGeneration = 1
        XCTAssertTrue(loader.load(node, source: "created.png", resolver: resolver))
        // Presenter applies initial props inside create, then registers the view.
        presenter.views[node.id] = node
        settle { node.raster != nil }
        XCTAssertEqual(node.raster?.image.naturalSize, CGSize(width: 120, height: 80))
    }
    func testMetadataAdmissionQueuesLateImagesAndEventuallyPaintsEveryOne() throws {
        let (root, resolver, presenter, first, loader, window) = try fixture()
        var nodes = [first]
        defer {
            loader.shutdown(); nodes.forEach { $0.raster = nil }; window.close()
            try? FileManager.default.removeItem(at: root)
        }
        // Hold inspection still so this deterministically crosses the 64-source
        // metadata cap. The remaining images must become bounded interests,
        // rather than one-shot refusals that need an unrelated prop update.
        loader.setPaused(true)
        for index in 0..<70 { try png(root, "burst-\(index).png", width: 32, height: 24, identity: index) }
        for index in 0..<70 {
            let node: NodeView
            if index == 0 { node = first }
            else {
                node = NodeView(id: UInt32(index + 1), kind: "image", presenter: presenter)
                nodes.append(node); presenter.views[node.id] = node; presenter.viewport.addSubview(node)
            }
            node.frame = NSRect(x: 0, y: 0, width: 32, height: 24)
            node.loadGeneration = 1
            XCTAssertTrue(loader.load(node, source: "burst-\(index).png", resolver: resolver))
        }
        XCTAssertEqual(loader.diagnostics["viewInterests"] as? Int, 64)
        XCTAssertEqual(loader.diagnostics["deferredAdmission"] as? Int, 6)
        XCTAssertEqual(loader.loadingOnScreen, 70)
        loader.setPaused(false)
        settle { nodes.allSatisfy { $0.raster != nil } }
        XCTAssertEqual(loader.diagnostics["deferredAdmission"] as? Int, 0)
        XCTAssertEqual(loader.diagnostics["decoded"] as? Int, 70)
    }
    func testReplacementAtSourceCapReclaimsColdIdentityWithoutLosingOldPixels() throws {
        let (root, resolver, presenter, first, loader, window) = try fixture(sourceLimit: 3, metadataLimit: 3)
        let second = NodeView(id: 2, kind: "image", presenter: presenter)
        presenter.views[2] = second; presenter.viewport.addSubview(second)
        second.frame = first.frame
        defer {
            loader.shutdown(); first.raster = nil; second.raster = nil; window.close()
            try? FileManager.default.removeItem(at: root)
        }
        for (index, name) in ["cold.png", "a.png", "b.png", "replacement.png"].enumerated() {
            try png(root, name, width: 32, height: 24, identity: index)
        }
        first.loadGeneration = 1
        loader.load(first, source: "cold.png", resolver: resolver)
        settle { first.raster != nil }
        let coldPixels = first.raster
        loader.cancel(first.id)
        first.loadGeneration += 1
        loader.load(first, source: "a.png", resolver: resolver)
        second.loadGeneration = 1
        loader.load(second, source: "b.png", resolver: resolver)
        settle { loader.diagnostics["decoded"] as? Int == 3 }
        let old = first.raster
        first.loadGeneration += 1
        XCTAssertTrue(loader.load(first, source: "replacement.png", resolver: resolver))
        XCTAssertTrue(first.raster === old, "replacement retains the painted lease while admission runs")
        settle { first.raster !== old }
        XCTAssertEqual(loader.diagnostics["deferredAdmission"] as? Int, 0)
        XCTAssertLessThanOrEqual(loader.diagnostics["sources"] as? Int ?? .max, 3)
        withExtendedLifetime(coldPixels) {}
    }
    func testDeferredAdmissionContinuesPastBusyAndSharesNewlyAdmittedSource() throws {
        let (root, resolver, presenter, first, loader, window) = try fixture(sourceLimit: 1, metadataLimit: 1)
        var nodes = [first]
        for id in 2...4 {
            let node = NodeView(id: UInt32(id), kind: "image", presenter: presenter)
            node.frame = first.frame; node.loadGeneration = 1
            presenter.views[node.id] = node; presenter.viewport.addSubview(node); nodes.append(node)
        }
        defer {
            loader.shutdown(); window.close(); try? FileManager.default.removeItem(at: root)
        }
        first.loadGeneration = 1
        loader.load(first, source: "occupied", resolver: resolver)
        loader.load(nodes[1], source: "shared", resolver: resolver)
        loader.load(nodes[2], source: "blocked", resolver: resolver)
        loader.load(nodes[3], source: "shared", resolver: resolver)
        XCTAssertEqual(loader.diagnostics["deferredAdmission"] as? Int, 3)
        loader.cancel(first.id)
        settle {
            loader.diagnostics["viewInterests"] as? Int == 2
                && loader.diagnostics["deferredAdmission"] as? Int == 1
        }
        loader.cancel(nodes[1].id); loader.cancel(nodes[3].id)
        settle { loader.diagnostics["deferredAdmission"] as? Int == 0 }
    }
    #if DEBUG
    func testTrimWakesADeferredAdmissionPass() throws {
        let (root, _, _, node, loader, window) = try fixture()
        defer { loader.shutdown(); node.raster = nil; window.close(); try? FileManager.default.removeItem(at: root) }
        let before = loader.testReconciliations
        loader.trimCold()
        settle { loader.testReconciliations > before }
    }
    #endif
    func testReplacementKeepsBackingUntilMatchingAcceptance() throws {
        let (root, resolver, presenter, node, loader, window) = try fixture()
        defer { loader.shutdown(); node.raster = nil; window.close(); try? FileManager.default.removeItem(at: root) }
        try png(root, "a.png", width: 4000, height: 2000, identity: 1)
        try png(root, "b.png", width: 64, height: 64, identity: 2)
        try png(root, "c.png", width: 120, height: 80, identity: 3)
        var intrinsic = CGSize.zero
        presenter.onIntrinsic = { sizes in intrinsic = sizes.last?.1 ?? .zero }
        node.loadGeneration = 1
        loader.load(node, source: "a.png", resolver: resolver)
        settle { node.raster != nil }
        let a = try XCTUnwrap(node.raster)
        XCTAssertEqual(intrinsic, CGSize(width: 4000, height: 2000))
        node.loadGeneration = 2
        loader.load(node, source: "b.png", resolver: resolver)
        node.loadGeneration = 3
        loader.load(node, source: "c.png", resolver: resolver)
        XCTAssertTrue(node.raster === a)
        XCTAssertEqual(intrinsic, a.image.naturalSize)
        settle { node.raster?.image.naturalSize == CGSize(width: 120, height: 80) }
        XCTAssertEqual(intrinsic, CGSize(width: 120, height: 80))
        // Old A remains a charged alias while C is accepted; reset cannot debit A.
        loader.reset()
        XCTAssertTrue((loader.diagnostics["residentBytes"] as? UInt64 ?? 0) >= UInt64((a as! NativeRasterLease).decoded.residentBytes))
    }
    func testTwentyGroupsOfDistinctReplacementsBoundSourceMaps() throws {
        let (root, resolver, presenter, node, loader, window) = try fixture()
        defer { loader.shutdown(); node.raster = nil; window.close(); try? FileManager.default.removeItem(at: root); withExtendedLifetime(presenter) {} }
        // 240 distinct sources, produced on demand: never allocate a 25k-image fixture.
        // A decoded pixel, whatever byte order the decoder chose (BGRA here):
        // each source's red differs, so each first pixel does.
        var seen = Set<UInt32>()
        var first: NativeRasterLease?
        for traversal in 0..<20 {
            for row in 0..<12 {
                let identity = traversal * 12 + row
                let name = "row-\(identity).png"
                try png(root, name, width: 120, height: 60, identity: identity)
                node.loadGeneration += 1
                let before = node.raster
                loader.load(node, source: name, resolver: resolver)
                settle { node.raster != nil && node.raster !== before }
                if identity == 0 { first = node.raster as? NativeRasterLease }
                let bitmap = try XCTUnwrap(node.raster?.image.image)
                let bytes = try XCTUnwrap(bitmap.dataProvider?.data)
                seen.insert(UnsafeRawPointer(CFDataGetBytePtr(bytes)).loadUnaligned(as: UInt32.self))
                let s = loader.diagnostics
                XCTAssertTrue((s["peakBytes"] as? UInt64 ?? UInt64.max) <= 32 * 1024 * 1024)
                XCTAssertTrue((s["running"] as? UInt64 ?? UInt64.max) <= UInt64(RasterWorkers.shared.workerCount))
                XCTAssertTrue((s["deliveryCells"] as? UInt64 ?? UInt64.max) <= UInt64(RasterWorkers.deliveryCells))
                XCTAssertTrue((s["pending"] as? UInt64 ?? UInt64.max) <= 64)
                XCTAssertTrue((s["subscribers"] as? UInt64 ?? UInt64.max) <= 1024)
                XCTAssertTrue((s["coldEntries"] as? UInt64 ?? UInt64.max) <= 256)
                XCTAssertTrue((s["sources"] as? Int ?? Int.max) <= RasterLoader.coldSources + 66)
                try FileManager.default.removeItem(at: root.appendingPathComponent(name))
            }
        }
        XCTAssertEqual(seen.count, 240)
        XCTAssertEqual(loader.diagnostics["decoded"] as? Int, 240)
        // A stays pinned while >64 cold source identities come and go. Its
        // original file is already deleted: a lost identity cannot pass by
        // silently decoding it a second time.
        let again = NodeView(id: 2, kind: "image", presenter: presenter)
        presenter.views[2] = again; presenter.viewport.addSubview(again); again.frame = node.frame
        loader.load(again, source: "row-0.png", resolver: resolver)
        settle { again.raster != nil }
        XCTAssertTrue(again.raster?.image.image === first?.image.image)
        XCTAssertEqual(loader.diagnostics["decoded"] as? Int, 240)

        // Same name, explicitly new immutable generation must not alias A.
        try png(root, "row-0.png", width: 120, height: 60, identity: 250)
        loader.invalidate("row-0.png"); again.loadGeneration += 1
        loader.load(again, source: "row-0.png", resolver: resolver)
        settle { again.raster != nil && again.raster?.image.image !== first?.image.image }
        XCTAssertEqual(loader.diagnostics["decoded"] as? Int, 241)
        let providerAlias = try XCTUnwrap(first?.image.image)
        first = nil; node.raster = nil; again.raster = nil; loader.reset()
        XCTAssertEqual(loader.diagnostics["sources"] as? Int, 0)
        XCTAssertEqual(loader.diagnostics["subscribers"] as? UInt64, 0)
        // Exact cannot claim eviction freed a painter/framework alias. The
        // standalone provider-drop test checks the eventual last-owner release.
        withExtendedLifetime(providerAlias) {
            XCTAssertTrue((loader.diagnostics["residentBytes"] as? UInt64 ?? 0) >= UInt64(providerAlias.bytesPerRow * providerAlias.height))
        }
    }
    func testDownsizedAdmissionDoesNotRestartOnUnchangedLayout() throws {
        let (root, resolver, presenter, node, loader, window) = try fixture()
        defer { loader.shutdown(); presenter.views.values.forEach { $0.raster = nil }; window.close(); try? FileManager.default.removeItem(at: root) }
        var nodes = [node]
        for i in 0..<30 {
            let item = i == 0 ? node : NodeView(id: UInt32(i + 1), kind: "image", presenter: presenter)
            if i > 0 { nodes.append(item); presenter.views[item.id] = item; presenter.viewport.addSubview(item) }
            item.frame = CGRect(x: 0, y: 0, width: 1200, height: 600)
            try autoreleasepool { try png(root, "pressure-\(i).png", width: 1200, height: 600, identity: i) }
            item.loadGeneration = 1
            loader.load(item, source: "pressure-\(i).png", resolver: resolver)
        }
        settle { nodes.allSatisfy { $0.raster != nil } }
        let reduced = try XCTUnwrap(nodes.first { ($0.raster?.image.image.width ?? 1200) < 1200 })
        let image = reduced.raster
        let cancellations = loader.diagnostics["cancelled"] as? UInt64
        for _ in 0..<100 { loader.resized(reduced) }
        XCTAssertEqual(loader.diagnostics["cancelled"] as? UInt64, cancellations)
        XCTAssertTrue(reduced.raster === image)
    }
    func testMetadataBootstrapUpgradesOnceRealGeometryIsKnown() throws {
        let (root, resolver, presenter, node, loader, window) = try fixture()
        defer { loader.shutdown(); node.raster = nil; window.close(); try? FileManager.default.removeItem(at: root) }
        try png(root, "bootstrap.png", width: 1200, height: 600, identity: 50)
        node.frame = .zero; node.loadGeneration += 1
        presenter.onIntrinsic = { sizes in
            node.frame = CGRect(origin: .zero, size: sizes.last?.1 ?? .zero); loader.resized(node)
        }
        loader.load(node, source: "bootstrap.png", resolver: resolver)
        settle { node.raster?.image.image.width == 1200 }
        let decoded = loader.diagnostics["decoded"] as? Int
        for _ in 0..<100 { loader.resized(node) }
        XCTAssertEqual(loader.diagnostics["decoded"] as? Int, decoded)
    }
    func testFragmentLoadingEndsAtTheFirstImageOutcome() throws {
        let (root, resolver, presenter, node, loader, window) = try fixture()
        defer { loader.shutdown(); node.raster = nil; window.close(); try? FileManager.default.removeItem(at: root) }
        try png(root, "picture.png", width: 1200, height: 600, identity: 51)
        node.loadGeneration += 1
        loader.testRequest = { _ in (0, 8) }
        loader.load(node, source: "picture.png", resolver: resolver)
        XCTAssertTrue(loader.loading(inside: node))
        loader.testRequest = nil
        loader.reconcile()
        settle { node.raster != nil }
        XCTAssertFalse(loader.loading(inside: node))
        loader.testRequest = { _ in (0, 8) }
        node.frame.size = CGSize(width: 400, height: 200)
        loader.resized(node)
        XCTAssertNotNil(node.raster, "a resolution retry keeps the first picture")
        XCTAssertGreaterThan(loader.loadingOnScreen, 0)
        XCTAssertFalse(loader.loading(inside: node), "a resolution retry cannot prolong fragment alignment")
        node.loadGeneration += 1
        loader.load(node, source: "replacement.png", resolver: resolver)
        XCTAssertTrue(loader.loading(inside: node), "a new source has its own outcome")
    }
    func testRetiringTwoHangingHTTPInspectionsFreesWorkersForAnotherSession() throws {
        for operation in ["cancel", "reset", "pause", "shutdown"] {
            let server = try HangingRasterHTTP()
            defer { server.stop() }
            let (root, resolver, presenter, first, loader, window) = try fixture()
            let other = RasterLoader()
            defer { loader.shutdown(); other.shutdown(); presenter.views.values.forEach { $0.raster = nil }; window.close(); try? FileManager.default.removeItem(at: root) }
            let second = NodeView(id: 2, kind: "image", presenter: presenter)
            let local = NodeView(id: 3, kind: "image", presenter: presenter)
            presenter.views[2] = second; presenter.views[3] = local
            presenter.viewport.addSubview(second); presenter.viewport.addSubview(local)
            second.frame = first.frame; local.frame = first.frame
            loader.load(first, source: "http://127.0.0.1:\(server.port)/a", resolver: resolver)
            loader.load(second, source: "http://127.0.0.1:\(server.port)/b", resolver: resolver)
            settle { server.accepted == 2 }
            switch operation {
            case "cancel": loader.cancel(first.id); loader.cancel(second.id)
            case "reset": loader.reset()
            case "pause": loader.setPaused(true)
            default: loader.shutdown()
            }
            try png(root, "local.png", width: 120, height: 60, identity: 90)
            other.load(local, source: "local.png", resolver: resolver)
            // No main-runloop progress: the hanging downloads hold no worker,
            // so another session inspects local metadata independently.
            let hang = Date(timeIntervalSinceNow: 300)
            while (other.diagnostics["metadataReads"] as? Int ?? 0) == 0 && Date() < hang { Thread.sleep(forTimeInterval: 0.005) }
            XCTAssertEqual(other.diagnostics["metadataReads"] as? Int, 1)
            settle { local.raster != nil }
            XCTAssertEqual(server.accepted, 2) // server still never replied
            // The downloads are cancelled, not left waiting on the server.
            let closing = Date(timeIntervalSinceNow: 10)
            while server.closed < 2 && Date() < closing { RunLoop.main.run(mode: .default, before: Date(timeIntervalSinceNow: 0.01)) }
            XCTAssertEqual(server.closed, 2, operation)
        }
    }
    /// Remote images download at once, as a page's do, and none holds a
    /// worker: a local image paints while the downloads wait on the network.
    func testRemoteImagesDownloadTogetherWhileALocalOnePaints() throws {
        let (root, resolver, presenter, first, loader, window) = try fixture()
        defer { loader.shutdown(); presenter.views.values.forEach { $0.raster = nil }; window.close(); try? FileManager.default.removeItem(at: root) }
        try png(root, "body.png", width: 40, height: 40, identity: 3)
        try png(root, "local.png", width: 40, height: 40, identity: 4)
        let server = try GatedRasterHTTP(body: Data(contentsOf: root.appendingPathComponent("body.png")))
        defer { server.stop() }
        var nodes = [first]
        for id in 2...5 {
            let node = NodeView(id: UInt32(id), kind: "image", presenter: presenter)
            presenter.views[node.id] = node; presenter.viewport.addSubview(node); node.frame = first.frame
            nodes.append(node)
        }
        for (i, node) in nodes.dropLast().enumerated() {
            loader.load(node, source: "http://127.0.0.1:\(server.port)/\(i)", resolver: resolver)
        }
        let together = Date(timeIntervalSinceNow: 10)
        while server.waiting < 4 && Date() < together { RunLoop.main.run(mode: .default, before: Date(timeIntervalSinceNow: 0.01)) }
        XCTAssertEqual(server.waiting, 4, "the four requests are in flight together")
        loader.load(nodes[4], source: "local.png", resolver: resolver)
        settle { nodes[4].raster != nil }
        server.open()
        settle { nodes.allSatisfy { $0.raster != nil } }
    }
    func testExpiredResolverAndReplacementRootDoNotReuseOldPixels() throws {
        let (root, _, presenter, node, loader, window) = try fixture()
        let replacementRoot = root.appendingPathComponent("replacement")
        try FileManager.default.createDirectory(at: replacementRoot, withIntermediateDirectories: false)
        defer { loader.shutdown(); node.raster = nil; window.close(); try? FileManager.default.removeItem(at: root); withExtendedLifetime(presenter) {} }
        try png(root, "same.png", width: 120, height: 60, identity: 10)
        try png(replacementRoot, "same.png", width: 90, height: 45, identity: 20)
        var old: AssetResolver? = AssetResolver(root: root)
        weak var expired = old
        loader.load(node, source: "same.png", resolver: old!)
        settle { node.raster != nil }
        let oldBacking = node.raster
        old = nil
        settle { expired == nil }
        let replacement = AssetResolver(root: replacementRoot)
        node.loadGeneration += 1
        loader.load(node, source: "same.png", resolver: replacement)
        settle { node.raster != nil && node.raster !== oldBacking }
        XCTAssertEqual(node.raster?.image.naturalSize, CGSize(width: 90, height: 45))
        // The image layer takes the new pixels at once (LLP 1100 D9).
        if let layer = node.imageLayer { XCTAssertTrue((layer.contents as AnyObject?) === node.raster?.image.image) }
        XCTAssertEqual(oldBacking?.image.naturalSize, CGSize(width: 120, height: 60))
        expired = nil
    }
    func testMetadataProgressWhileDecodeAdmissionIsContinuouslyReplenished() throws {
        let (root, resolver, presenter, node, loader, window) = try fixture()
        defer { loader.shutdown(); node.raster = nil; window.close(); try? FileManager.default.removeItem(at: root); withExtendedLifetime(presenter) {} }
        let flood = RasterAdmissionFlood()
        defer { flood.stop() }
        try png(root, "local.png", width: 120, height: 60, identity: 70)
        loader.load(node, source: "local.png", resolver: resolver)
        settle { node.raster != nil }
        XCTAssertTrue(flood.admitted > 32)
        XCTAssertEqual(loader.diagnostics["metadataReads"] as? Int, 1)
    }
    /// `cover` scales the image until both axes fill the box, so the decode
    /// is as long as the overflowing axis needs (a browser decodes for the
    /// size it paints), not the box's longest side.
    func testACoverImageDecodesForTheAxisThatOverflows() throws {
        let (root, resolver, presenter, node, loader, window) = try fixture()
        defer { loader.shutdown(); node.raster = nil; window.close(); try? FileManager.default.removeItem(at: root); withExtendedLifetime(presenter) {} }
        try png(root, "wide.png", width: 800, height: 100, identity: 11)
        node.frame = NSRect(x: 0, y: 0, width: 100, height: 50)
        node.style = ["object_fit": .string("cover")]
        node.loadGeneration = 1
        loader.load(node, source: "wide.png", resolver: resolver)
        settle { node.raster != nil }
        let scale = window.backingScaleFactor
        // Height fills at half the source's scale: 800 × 0.5, at the screen's scale.
        XCTAssertEqual(node.raster?.image.image.width, min(800, Int(400 * scale)))
    }
    /// A picture the core holds, shown again by a new view (a row scrolled back
    /// on): its request is a cache hit, taken in the pass that makes it.
    private func remount(_ name: String) throws -> (URL, AssetResolver, Presenter, NodeView, NodeView, RasterLoader, NSWindow) {
        let (root, resolver, presenter, first, loader, window) = try fixture()
        try png(root, name, width: 100, height: 50, identity: 31)
        first.loadGeneration = 1
        XCTAssertTrue(loader.load(first, source: name, resolver: resolver))
        settle { first.raster != nil }
        // The row leaves: its view goes, the pixels stay in the core, cold.
        loader.cancel(first.id); first.raster = nil
        let second = NodeView(id: 2, kind: "image", presenter: presenter)
        presenter.views[2] = second; presenter.viewport.addSubview(second)
        second.frame = first.frame; second.loadGeneration = 1
        return (root, resolver, presenter, first, second, loader, window)
    }
    func testACachedPictureLandsInOnePass() throws {
        let (root, resolver, presenter, first, second, loader, window) = try remount("again.png")
        defer { loader.shutdown(); second.raster = nil; window.close(); try? FileManager.default.removeItem(at: root); withExtendedLifetime((presenter, first)) {} }
        XCTAssertTrue(loader.load(second, source: "again.png", resolver: resolver))
        // One pass the wake runs, with no turn of the run loop: it asks and takes the hit.
        loader.reconcile(.wake)
        XCTAssertNotNil(second.raster)
    }
    func testARemountedRowPaintsInTheBatchThatMountsIt() throws {
        let (root, resolver, presenter, first, second, loader, window) = try remount("row.png")
        defer { loader.shutdown(); second.raster = nil; window.close(); try? FileManager.default.removeItem(at: root); withExtendedLifetime((presenter, first)) {} }
        presenter.testInBatch { XCTAssertTrue(loader.load(second, source: "row.png", resolver: resolver)) }
        // The batch's end painted it: the row and its photo commit together.
        XCTAssertNotNil(second.raster)
    }
    func testAMountPassPublishesSizesAndEventsOnTheNextTurn() throws {
        let (root, resolver, presenter, first, second, loader, window) = try remount("later.png")
        defer { loader.shutdown(); second.raster = nil; window.close(); try? FileManager.default.removeItem(at: root); withExtendedLifetime((presenter, first)) {} }
        var sizes: [(UInt32, CGSize?)] = []
        presenter.onIntrinsic = { sizes += $0 }
        let announced = loader.testAnnounced.count
        presenter.testInBatch { XCTAssertTrue(loader.load(second, source: "later.png", resolver: resolver)) }
        XCTAssertNotNil(second.raster)
        // LLP 1011, "Events": `load` and the size go out on the next main turn, never inside the batch.
        XCTAssertFalse(sizes.contains { $0.0 == 2 })
        XCTAssertEqual(loader.testAnnounced.count, announced)
        settle { sizes.contains { $0.0 == 2 } && loader.testAnnounced.contains { $0.view == 2 } }
    }
    func testADirectPassInsideABatchPublishesNothing() throws {
        let (root, resolver, presenter, first, second, loader, window) = try remount("direct.png")
        defer { loader.shutdown(); second.raster = nil; window.close(); try? FileManager.default.removeItem(at: root); withExtendedLifetime((presenter, first)) {} }
        var sizes: [(UInt32, CGSize?)] = []
        presenter.onIntrinsic = { sizes += $0 }
        // A retry, a resize or a display change asks inside the batch: it leaves the hit to a later pass,
        // and nothing reaches the runner while the batch applies.
        presenter.testInBatch {
            XCTAssertTrue(loader.load(second, source: "direct.png", resolver: resolver))
            loader.reconcile()
            XCTAssertNil(second.raster)
            XCTAssertTrue(sizes.isEmpty)
        }
        XCTAssertNotNil(second.raster)
        XCTAssertTrue(sizes.isEmpty)
        settle { sizes.contains { $0.0 == 2 } }
    }
    func testAMountPassSkippedWhilePausedLeavesLaterOnesScheduled() throws {
        let (root, resolver, presenter, first, second, loader, window) = try remount("paused.png")
        let third = NodeView(id: 3, kind: "image", presenter: presenter)
        defer { loader.shutdown(); second.raster = nil; third.raster = nil; window.close(); try? FileManager.default.removeItem(at: root); withExtendedLifetime((presenter, first)) {} }
        // The host leaves its window inside the batch: its mount pass does nothing.
        presenter.testInBatch {
            XCTAssertTrue(loader.load(second, source: "paused.png", resolver: resolver))
            loader.setPaused(true)
        }
        loader.setPaused(false)
        settle { second.raster != nil }
        // A later batch still paints its cached row at its end.
        loader.cancel(second.id); second.raster = nil
        presenter.views[3] = third; presenter.viewport.addSubview(third)
        third.frame = second.frame; third.loadGeneration = 1
        presenter.testInBatch { XCTAssertTrue(loader.load(third, source: "paused.png", resolver: resolver)) }
        XCTAssertNotNil(third.raster)
    }
    func testAMountPassTakesNothingNotReady() throws {
        let (root, resolver, presenter, first, loader, window) = try fixture()
        let second = NodeView(id: 2, kind: "image", presenter: presenter)
        defer { loader.shutdown(); first.raster = nil; second.raster = nil; window.close(); try? FileManager.default.removeItem(at: root); withExtendedLifetime(presenter) {} }
        try png(root, "fresh.png", width: 1600, height: 800, identity: 41)
        // Its header read and one small decode held: a larger view asks for a decode the core lacks.
        first.loadGeneration = 1
        XCTAssertTrue(loader.load(first, source: "fresh.png", resolver: resolver))
        settle { first.raster != nil }
        loader.cancel(first.id); first.raster = nil
        presenter.views[2] = second; presenter.viewport.addSubview(second)
        second.frame = NSRect(x: 0, y: 0, width: 300, height: 150); second.loadGeneration = 1
        // Its decode is declined once, as a busy system's is: never ready while the batch ends.
        loader.testDecline(next: 1)
        let passes = loader.testReconciliations
        presenter.testInBatch { XCTAssertTrue(loader.load(second, source: "fresh.png", resolver: resolver)) }
        XCTAssertEqual(loader.testReconciliations, passes + 1, "the mount pass ran")
        XCTAssertNil(second.raster)
        // The worker decodes it again after the decline's delay, and a later turn paints it, as before.
        settle { second.raster != nil }
    }
    /// A picture whose header the core has read and whose first decode it
    /// holds, cancelled: a new, larger view of it asks for a decode the core
    /// lacks, as a boot's batch does.
    private func primed(_ name: String, identity: Int) throws -> (URL, AssetResolver, Presenter, NodeView, NodeView, RasterLoader, NSWindow) {
        let (root, resolver, presenter, first, loader, window) = try fixture()
        try png(root, name, width: 1600, height: 800, identity: identity)
        first.loadGeneration = 1
        XCTAssertTrue(loader.load(first, source: name, resolver: resolver))
        settle { first.raster != nil }
        loader.cancel(first.id); first.raster = nil
        let node = NodeView(id: 2, kind: "image", presenter: presenter)
        presenter.views[2] = node; presenter.viewport.addSubview(node)
        node.frame = NSRect(x: 0, y: 0, width: 300, height: 150); node.loadGeneration = 1
        return (root, resolver, presenter, first, node, loader, window)
    }
    /// A boot asked for a picture and a worker decoded it while the boot still
    /// applied. The boot's end takes it, so it paints in the boot's first
    /// frame, not on the wake a turn later.
    func testABootPassPaintsAPictureDecodedWhileTheBootApplied() throws {
        let (root, resolver, presenter, first, node, loader, window) = try primed("boot.png", identity: 51)
        defer { loader.shutdown(); node.raster = nil; window.close(); try? FileManager.default.removeItem(at: root); withExtendedLifetime((presenter, first)) {} }
        XCTAssertTrue(loader.load(node, source: "boot.png", resolver: resolver))
        // A direct pass asks and leaves what it finds ready to a later pass.
        loader.reconcile()
        XCTAssertNil(node.raster)
        // The worker decodes while main is still busy: no turn of the run loop, so no wake runs.
        let deadline = Date().addingTimeInterval(60)
        while !loader.testReady(node.id), Date() < deadline { Thread.sleep(forTimeInterval: 0.005) }
        XCTAssertTrue(loader.testReady(node.id), "the worker decoded it")
        var sizes: [(UInt32, CGSize?)] = []
        presenter.onIntrinsic = { sizes += $0 }
        let announced = loader.testAnnounced.count
        loader.bootPass()
        XCTAssertNotNil(node.raster, "on its layer in the boot's transaction")
        // LLP 1011, "Events": its size and `load` go out on the next main turn.
        XCTAssertTrue(sizes.isEmpty)
        XCTAssertEqual(loader.testAnnounced.count, announced)
        settle { sizes.contains { $0.0 == node.id } && loader.testAnnounced.contains { $0.view == node.id } }
    }
    /// A picture whose header is read and which nothing has asked for yet: a
    /// boot pass leaves it to the wake, which asks.
    func testABootPassTakesNothingNotReadyAndAsksForNothing() throws {
        let (root, resolver, presenter, first, node, loader, window) = try primed("later.png", identity: 52)
        defer { loader.shutdown(); node.raster = nil; window.close(); try? FileManager.default.removeItem(at: root); withExtendedLifetime((presenter, first)) {} }
        XCTAssertTrue(loader.load(node, source: "later.png", resolver: resolver))
        var asked = 0
        loader.testRequest = { _ in asked += 1; return (0, nil) }
        loader.bootPass()
        XCTAssertEqual(asked, 0, "a boot pass makes no request")
        // The same pass as a direct one asks: the header is in, so the count proves something.
        loader.reconcile()
        XCTAssertEqual(asked, 1, "a direct pass asks for it")
        XCTAssertNil(node.raster)
        loader.testRequest = nil
    }
    /// Cold pixels are evicted before a decode waits, so pixels no view
    /// holds never lower the resolution a visible image decodes at.
    func testColdPixelsDoNotLowerAResolution() throws {
        let (root, resolver, presenter, node, loader, window) = try fixture()
        defer { loader.shutdown(); node.raster = nil; window.close(); try? FileManager.default.removeItem(at: root); withExtendedLifetime(presenter) {} }
        let scale = window.backingScaleFactor
        node.frame = NSRect(x: 0, y: 0, width: 1000 / scale, height: 1000 / scale)
        for i in 0..<6 {
            try autoreleasepool { try png(root, "cold-\(i).png", width: 1000, height: 1000, identity: 20 + i) }
            let before = node.raster
            node.loadGeneration += 1
            loader.load(node, source: "cold-\(i).png", resolver: resolver)
            settle { node.raster != nil && node.raster !== before }
            XCTAssertEqual(node.raster?.image.image.width, 1000, "image \(i)")
        }
        XCTAssertTrue((loader.diagnostics["coldBytes"] as? UInt64 ?? 0) > 0)
    }
}

/// Continuously replenished metadata-ready demands compete at the real worker
/// admission boundary. They have no native backend and fail after admission;
/// this tests metadata/decode turn fairness, not decoder throughput.
private final class RasterAdmissionFlood: @unchecked Sendable {
    private let session = exact_raster_session_create(0)
    private let lock = NSLock()
    private var running = true
    private var count = 0
    private let done = DispatchSemaphore(value: 0)
    var admitted: Int { lock.lock(); defer { lock.unlock() }; return count }
    init() {
        DispatchQueue.global().async { [self] in
            var requests = [UInt64](repeating: 0, count: 32)
            var serial: UInt64 = 0
            while true {
                lock.lock(); let keepGoing = running; lock.unlock()
                if !keepGoing { break }
                for i in requests.indices {
                    let status = exact_raster_status(session, requests[i])
                    if requests[i] == 0 || status >= 100 {
                        exact_raster_cancel(session, requests[i]); serial += 1
                        var d = ExactRasterDemand()
                        d.view = UInt64(i); d.view_generation = 1; d.source = serial; d.generation = 1
                        d.width = 1; d.height = 1; d.natural_width = 1; d.natural_height = 1
                        d.encoded_bytes = 4; d.header_bytes = 4; d.stride = 4; d.variant = RasterVariant.own8
                        requests[i] = exact_raster_request(session, d)
                        if requests[i] != 0 { lock.lock(); count += 1; lock.unlock() }
                    }
                }
            }
            exact_raster_session_control(session, 3); done.signal()
        }
    }
    func stop() { lock.lock(); running = false; lock.unlock(); done.wait() }
}

/// Loopback-only fixture. It accepts two HTTP connections and sends no bytes;
/// the native source cancellation, not a server response, must end them
/// (`closed` counts the connections the client closed).
private final class HangingRasterHTTP: @unchecked Sendable {
    private let listener: Int32
    private let lock = NSLock()
    private var clients: [Int32] = []
    private var ended = 0
    let port: UInt16
    var accepted: Int { lock.lock(); defer { lock.unlock() }; return clients.count }
    var closed: Int { lock.lock(); defer { lock.unlock() }; return ended }
    init() throws {
        let fd = socket(AF_INET, SOCK_STREAM, 0)
        listener = fd
        guard fd >= 0 else { throw NSError(domain: "socket", code: 1) }
        var address = sockaddr_in()
        address.sin_len = UInt8(MemoryLayout<sockaddr_in>.size); address.sin_family = sa_family_t(AF_INET)
        address.sin_addr.s_addr = inet_addr("127.0.0.1")
        let bound = withUnsafePointer(to: &address) { p in p.withMemoryRebound(to: sockaddr.self, capacity: 1) { bind(fd, $0, socklen_t(MemoryLayout<sockaddr_in>.size)) } }
        guard bound == 0, listen(listener, 2) == 0 else { close(listener); throw NSError(domain: "listen", code: 1) }
        var length = socklen_t(MemoryLayout<sockaddr_in>.size)
        _ = withUnsafeMutablePointer(to: &address) { p in p.withMemoryRebound(to: sockaddr.self, capacity: 1) { getsockname(fd, $0, &length) } }
        port = UInt16(bigEndian: address.sin_port)
        DispatchQueue.global().async { [self] in
            for _ in 0..<2 {
                let client = accept(listener, nil, nil)
                guard client >= 0 else { continue }
                lock.lock(); clients.append(client); lock.unlock()
                Thread.detachNewThread { [self] in
                    var buffer = [UInt8](repeating: 0, count: 4096)
                    while recv(client, &buffer, buffer.count, 0) > 0 {}
                    lock.lock(); ended += 1; lock.unlock()
                }
            }
        }
    }
    func stop() {
        shutdown(listener, SHUT_RDWR); close(listener)
        lock.lock(); let sockets = clients; clients.removeAll(); lock.unlock()
        for socket in sockets { shutdown(socket, SHUT_RDWR); close(socket) }
    }
}

/// Real Foundation cache behavior across separate sessions, using only loopback.
private final class CachingRasterHTTP: @unchecked Sendable {
    private let listener: Int32
    private let lock = NSLock()
    private var seen: [String] = []
    private var body: Data
    private var revision = 1
    let port: UInt16
    let refresh = DispatchSemaphore(value: 0)
    var requests: [String] { lock.lock(); defer { lock.unlock() }; return seen }
    func replace(_ body: Data) { lock.lock(); self.body = body; revision += 1; lock.unlock() }
    init(body: Data) throws {
        self.body = body
        let fd = socket(AF_INET, SOCK_STREAM, 0)
        listener = fd
        guard fd >= 0 else { throw NSError(domain: "socket", code: 1) }
        var address = sockaddr_in()
        address.sin_len = UInt8(MemoryLayout<sockaddr_in>.size); address.sin_family = sa_family_t(AF_INET)
        address.sin_addr.s_addr = inet_addr("127.0.0.1")
        let bound = withUnsafePointer(to: &address) { p in
            p.withMemoryRebound(to: sockaddr.self, capacity: 1) { bind(fd, $0, socklen_t(MemoryLayout<sockaddr_in>.size)) }
        }
        guard bound == 0, listen(fd, 8) == 0 else { close(fd); throw NSError(domain: "listen", code: 1) }
        var length = socklen_t(MemoryLayout<sockaddr_in>.size)
        _ = withUnsafeMutablePointer(to: &address) { p in
            p.withMemoryRebound(to: sockaddr.self, capacity: 1) { getsockname(fd, $0, &length) }
        }
        port = UInt16(bigEndian: address.sin_port)
        DispatchQueue.global().async { [self] in
            while true {
                let client = accept(listener, nil, nil)
                if client < 0 { break }
                respond(client); close(client)
            }
        }
    }
    private func respond(_ client: Int32) {
        var timeout = timeval(tv_sec: 2, tv_usec: 0), noPipe: Int32 = 1
        setsockopt(client, SOL_SOCKET, SO_RCVTIMEO, &timeout, socklen_t(MemoryLayout<timeval>.size))
        setsockopt(client, SOL_SOCKET, SO_NOSIGPIPE, &noPipe, socklen_t(MemoryLayout<Int32>.size))
        var buffer = [UInt8](repeating: 0, count: 4096), request = Data()
        while request.count < 8192 {
            let count = recv(client, &buffer, buffer.count, 0)
            if count <= 0 { return }
            request.append(contentsOf: buffer.prefix(count))
            if request.range(of: Data("\r\n\r\n".utf8)) != nil { break }
        }
        let text = String(decoding: request, as: UTF8.self)
        lock.lock(); seen.append(text); let body = self.body, revision = self.revision; lock.unlock()
        let validate = text.hasPrefix("GET /revalidate") || text.hasPrefix("GET /swr")
        let notModified = validate && text.lowercased().contains("if-none-match: \"raster-v\(revision)\"")
        // A refresh behind a stale image waits for the test to release it;
        // `must-revalidate`'s is slow
        if notModified, text.hasPrefix("GET /swr?") { _ = refresh.wait(timeout: .now() + 10) }
        let waits = ["must", "vary", "old", "aged", "skew", "asctime"].contains { text.hasPrefix("GET /swr-\($0)?") }
        if notModified, waits { Thread.sleep(forTimeInterval: 1.5) }
        let policy = text.hasPrefix("GET /no-store") ? "no-store"
            : text.hasPrefix("GET /swr-must?") ? "max-age=0, must-revalidate, stale-while-revalidate=60"
            : text.hasPrefix("GET /swr-aged?") ? "max-age=0, stale-while-revalidate=40"
            : text.hasPrefix("GET /swr-skew?") ? "max-age=0, stale-while-revalidate=31"
            : text.hasPrefix("GET /swr") ? "max-age=0, stale-while-revalidate=60"
            : validate ? "max-age=0, must-revalidate" : "public, max-age=3600"
        let date = DateFormatter(); date.locale = Locale(identifier: "en_US_POSIX")
        date.timeZone = TimeZone(secondsFromGMT: 0); date.dateFormat = "EEE, dd MMM yyyy HH:mm:ss 'GMT'"
        let payload = notModified ? Data() : body
        let extra = text.hasPrefix("GET /swr-vary?") ? "Vary: Accept-Language\r\n" : text.hasPrefix("GET /swr-old?") ? "Age: 120\r\n" : text.hasPrefix("GET /swr-aged?") || text.hasPrefix("GET /swr-skew?") ? "Age: 30\r\n" : ""
        let asctime = DateFormatter(); asctime.locale = Locale(identifier: "en_US_POSIX")
        asctime.timeZone = TimeZone(secondsFromGMT: 0); asctime.dateFormat = "EEE MMM d HH:mm:ss yyyy"
        let stamp = text.hasPrefix("GET /swr-asctime?") ? asctime.string(from: Date().addingTimeInterval(-3600)) : date.string(from: Date().addingTimeInterval(text.hasPrefix("GET /swr-aged?") ? -30 : text.hasPrefix("GET /swr-skew?") ? -20 : 0))
        let header = "HTTP/1.1 \(notModified ? "304 Not Modified" : "200 OK")\r\nDate: \(stamp)\r\nCache-Control: \(policy)\r\n\(extra)ETag: \"raster-v\(revision)\"\r\nContent-Type: image/png\r\nContent-Length: \(payload.count)\r\nConnection: close\r\n\r\n"
        let response = Data(header.utf8) + payload
        response.withUnsafeBytes { bytes in
            var offset = 0
            while offset < bytes.count {
                let sent = send(client, bytes.baseAddress!.advanced(by: offset), bytes.count - offset, 0)
                if sent <= 0 { break }; offset += sent
            }
        }
    }
    func stop() { shutdown(listener, SHUT_RDWR); close(listener) }
}

/// Loopback HTTP/1.1 with keep-alive. Each request waits for the test to
/// open the gate; `waiting` is how many wait.
private final class GatedRasterHTTP: @unchecked Sendable {
    private let listener: Int32
    private let lock = NSLock()
    private let gate = NSCondition()
    private var inFlight = 0, open_ = false
    private var clients: [Int32] = []
    let port: UInt16
    private let body: Data
    var waiting: Int { gate.lock(); defer { gate.unlock() }; return inFlight }
    init(body: Data) throws {
        self.body = body
        let fd = socket(AF_INET, SOCK_STREAM, 0)
        listener = fd
        guard fd >= 0 else { throw NSError(domain: "socket", code: 1) }
        var address = sockaddr_in()
        address.sin_len = UInt8(MemoryLayout<sockaddr_in>.size); address.sin_family = sa_family_t(AF_INET)
        address.sin_addr.s_addr = inet_addr("127.0.0.1")
        let bound = withUnsafePointer(to: &address) { p in p.withMemoryRebound(to: sockaddr.self, capacity: 1) { bind(fd, $0, socklen_t(MemoryLayout<sockaddr_in>.size)) } }
        guard bound == 0, listen(fd, 16) == 0 else { close(fd); throw NSError(domain: "listen", code: 1) }
        var length = socklen_t(MemoryLayout<sockaddr_in>.size)
        _ = withUnsafeMutablePointer(to: &address) { p in p.withMemoryRebound(to: sockaddr.self, capacity: 1) { getsockname(fd, $0, &length) } }
        port = UInt16(bigEndian: address.sin_port)
        Thread.detachNewThread { [self] in
            while true {
                let client = accept(listener, nil, nil)
                if client < 0 { break }
                lock.lock(); clients.append(client); lock.unlock()
                Thread.detachNewThread { [self] in serve(client) }
            }
        }
    }
    /// Lets every waiting request answer.
    func open() { gate.lock(); open_ = true; gate.broadcast(); gate.unlock() }
    private func serve(_ client: Int32) {
        var noPipe: Int32 = 1
        setsockopt(client, SOL_SOCKET, SO_NOSIGPIPE, &noPipe, socklen_t(MemoryLayout<Int32>.size))
        var buffer = [UInt8](repeating: 0, count: 4096), pending = Data()
        while true {
            while pending.range(of: Data("\r\n\r\n".utf8)) == nil {
                let count = recv(client, &buffer, buffer.count, 0)
                if count <= 0 { return }
                pending.append(contentsOf: buffer.prefix(count))
            }
            pending.removeSubrange(..<pending.range(of: Data("\r\n\r\n".utf8))!.upperBound)
            gate.lock()
            inFlight += 1
            let deadline = Date(timeIntervalSinceNow: 30)
            while !open_ && gate.wait(until: deadline) {}
            gate.unlock()
            let header = "HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nCache-Control: no-store\r\nContent-Length: \(body.count)\r\n\r\n"
            let response = Data(header.utf8) + body
            response.withUnsafeBytes { bytes in
                var offset = 0
                while offset < bytes.count {
                    let sent = send(client, bytes.baseAddress!.advanced(by: offset), bytes.count - offset, 0)
                    if sent <= 0 { break }; offset += sent
                }
            }
            gate.lock(); inFlight -= 1; gate.unlock()
        }
    }
    func stop() {
        shutdown(listener, SHUT_RDWR); close(listener)
        open()
        lock.lock(); let sockets = clients; clients.removeAll(); lock.unlock()
        for socket in sockets { shutdown(socket, SHUT_RDWR); close(socket) }
    }
}
#endif
