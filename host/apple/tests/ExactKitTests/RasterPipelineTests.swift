import XCTest
import CoreGraphics
import ImageIO
import Darwin
import CExact
#if os(macOS)
import AppKit
#else
import UIKit
#endif
@testable import ExactCore
@testable import ExactKit
@testable import ExactImages

/// Verifies the five #2327 image-pipeline fast paths: worker `Want` handoff,
/// complete-generation immutability, bounded HTTP cache memory capacity,
/// in-memory remote payloads (including animated GIF/WebP and SWR), and
/// threshold spool spillover with off-main cleanup.
final class RasterPipelineTests: XCTestCase {
    private struct Fixture {
        let root: URL
        let resolver: AssetResolver
        let presenter: Presenter
        let node: NodeView
        let loader: RasterLoader
        #if os(macOS)
        let window: NSWindow
        #else
        let window: UIWindow
        #endif
        func tearDown() {
            loader.shutdown()
            node.raster = nil
            #if os(macOS)
            window.close()
            #else
            window.isHidden = true
            #endif
            try? FileManager.default.removeItem(at: root)
            withExtendedLifetime(presenter) {}
        }
    }

    private func makeFixture(verified: [String: Data]? = nil) throws -> Fixture {
        let root = URL(fileURLWithPath: NSTemporaryDirectory())
            .appendingPathComponent("exact-pipeline-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: false)
        let presenter = Presenter()
        let node = NodeView(id: 1, kind: "image", presenter: presenter)
        presenter.views[1] = node
        node.frame = CGRect(x: 0, y: 0, width: 80, height: 40)
        #if os(macOS)
        _ = NSApplication.shared
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 320, height: 200),
                              styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = presenter.viewport
        presenter.viewport.addSubview(node)
        #else
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 320, height: 200))
        presenter.viewport.frame = window.bounds
        window.addSubview(presenter.viewport)
        presenter.viewport.addSubview(node)
        window.makeKeyAndVisible()
        #endif
        let resolver = try verified.map { try AssetResolver(root: root, verified: $0) } ?? AssetResolver(root: root)
        let loader = RasterLoader(budget: 32 * 1024 * 1024)
        return Fixture(root: root, resolver: resolver, presenter: presenter, node: node, loader: loader, window: window)
    }

    private func makePNG(width: Int, height: Int, r: CGFloat = 0.2, g: CGFloat = 0.5, b: CGFloat = 0.8) throws -> Data {
        let ctx = try XCTUnwrap(CGContext(data: nil, width: width, height: height, bitsPerComponent: 8,
            bytesPerRow: width * 4, space: CGColorSpace(name: CGColorSpace.sRGB)!,
            bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        ctx.setFillColor(CGColor(srgbRed: r, green: g, blue: b, alpha: 1))
        ctx.fill(CGRect(x: 0, y: 0, width: width, height: height))
        let data = NSMutableData()
        let dest = try XCTUnwrap(CGImageDestinationCreateWithData(data, "public.png" as CFString, 1, nil))
        CGImageDestinationAddImage(dest, try XCTUnwrap(ctx.makeImage()), nil)
        XCTAssertTrue(CGImageDestinationFinalize(dest))
        return data as Data
    }

    private func makeAnimatedGIF(_ colors: [(CGFloat, CGFloat, CGFloat)], size: Int = 16) throws -> Data {
        let data = NSMutableData()
        let dest = try XCTUnwrap(CGImageDestinationCreateWithData(data, "com.compuserve.gif" as CFString, colors.count, nil))
        CGImageDestinationSetProperties(dest, [kCGImagePropertyGIFDictionary: [kCGImagePropertyGIFLoopCount: 0]] as CFDictionary)
        for c in colors {
            let ctx = try XCTUnwrap(CGContext(data: nil, width: size, height: size, bitsPerComponent: 8,
                bytesPerRow: size * 4, space: CGColorSpace(name: CGColorSpace.sRGB)!,
                bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
            ctx.setFillColor(CGColor(srgbRed: c.0, green: c.1, blue: c.2, alpha: 1))
            ctx.fill(CGRect(x: 0, y: 0, width: size, height: size))
            CGImageDestinationAddImage(dest, try XCTUnwrap(ctx.makeImage()),
                [kCGImagePropertyGIFDictionary: [kCGImagePropertyGIFDelayTime: 0.1, kCGImagePropertyGIFUnclampedDelayTime: 0.1]] as CFDictionary)
        }
        XCTAssertTrue(CGImageDestinationFinalize(dest))
        return data as Data
    }

    private func pixel(_ image: CGImage, _ x: Int, _ y: Int) throws -> [UInt8] {
        let ctx = try XCTUnwrap(CGContext(data: nil, width: image.width, height: image.height, bitsPerComponent: 8,
            bytesPerRow: image.width * 4, space: CGColorSpace(name: CGColorSpace.sRGB)!,
            bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        ctx.draw(image, in: CGRect(x: 0, y: 0, width: image.width, height: image.height))
        let p = try XCTUnwrap(ctx.data).assumingMemoryBound(to: UInt8.self)
        let o = (y * image.width + x) * 4
        return [p[o], p[o + 1], p[o + 2], p[o + 3]]
    }

    /// `Want` handoff starts decode directly from `inspectOne` without waking
    /// main between header read and decode, and paints in a single reconcile.
    func testWantHandoffDecodesWithoutExtraMainThreadHop() throws {
        let f = try makeFixture()
        defer { f.tearDown() }
        let bytes = try makePNG(width: 120, height: 60)
        try bytes.write(to: f.root.appendingPathComponent("direct.png"))
        f.node.loadGeneration = 1
        let passesBefore = f.loader.testReconciliations
        XCTAssertTrue(f.loader.load(f.node, source: "direct.png", resolver: f.resolver))
        // Do NOT pump the main run loop yet: the worker must inspect the header
        // AND submit + finish the decode entirely off main.
        let deadline = Date().addingTimeInterval(15)
        while !f.loader.testReady(f.node.id) && Date() < deadline { Thread.sleep(forTimeInterval: 0.002) }
        XCTAssertTrue(f.loader.testReady(f.node.id), "worker finished decode without a main-thread hop")
        XCTAssertEqual(f.loader.testReconciliations, passesBefore, "zero reconcile passes ran while decoding")
        XCTAssertEqual(f.loader.testWorkerRequests, 1)
        // Now one main-thread wake delivers the already-ready bitmap.
        waitFor("picture delivered") { f.node.raster != nil }
        XCTAssertEqual(f.loader.testReconciliations - passesBefore, 1, "only the delivery reconcile runs")
        XCTAssertEqual(f.node.raster?.image.naturalSize, CGSize(width: 120, height: 60))
        XCTAssertEqual(f.loader.testAnnounced.map(\.failure), [nil])
    }

    func testResizeKeepsPendingAndLandedPixelsWhenTheDecodePlanMatches() throws {
        let f = try makeFixture()
        let entered = DispatchSemaphore(value: 0), release = DispatchSemaphore(value: 0)
        let lock = NSLock()
        var starts = 0
        defer { release.signal(); f.tearDown() }
        f.loader.testBackend.testBeforeDecode = {
            let first = lock.withLock { starts += 1; return starts == 1 }
            if first {
                entered.signal()
                _ = release.wait(timeout: .now() + 5)
            }
        }
        try makePNG(width: 160, height: 80).write(to: f.root.appendingPathComponent("sized.png"))
        f.node.frame.size = CGSize(width: 280, height: 140)
        f.node.loadGeneration = 1
        XCTAssertTrue(f.loader.load(f.node, source: "sized.png", resolver: f.resolver))
        guard entered.wait(timeout: .now() + 5) == .success else { return XCTFail("The worker never reached decode") }
        XCTAssertNil(f.node.raster)

        f.node.frame.size = CGSize(width: 208, height: 104)
        f.loader.resized(f.node)
        release.signal()
        waitFor("the view paints the full source", cap: 5) { f.node.raster?.image.image.width == 160 }
        let full = try XCTUnwrap(f.node.raster)
        XCTAssertEqual(lock.withLock { starts }, 1, "The same pixels take one worker decode")

        f.node.frame.size = CGSize(width: 280, height: 140)
        f.loader.resized(f.node)
        f.loader.reconcile(.wake)
        XCTAssertTrue(f.node.raster === full, "A landed picture keeps the same lease")

        f.node.frame.size = CGSize(width: 20, height: 10)
        f.loader.resized(f.node)
        XCTAssertTrue(f.node.raster === full, "A resize keeps the old pixels while its new decode runs")
        waitFor("the view paints the smaller decode", cap: 5) { f.node.raster?.image.image.width == 64 }
        XCTAssertEqual(lock.withLock { starts }, 2, "Only the real plan change starts another decode")
    }

    func testResizeReplansABudgetLimitedDecodeWhileAnotherPictureHoldsRoom() throws {
        let f = try makeFixture()
        let holder = NodeView(id: 2, kind: "image", presenter: f.presenter)
        holder.frame = CGRect(x: 100, y: 0, width: 40, height: 40)
        holder.applyStyle(["image_rendering": .string("pixelated")])
        f.presenter.views[holder.id] = holder
        f.presenter.viewport.addSubview(holder)
        defer { f.tearDown(); holder.raster = nil }

        try makePNG(width: 1024, height: 1024).write(to: f.root.appendingPathComponent("holder.png"))
        try makePNG(width: 4096, height: 4096).write(to: f.root.appendingPathComponent("large.png"))
        holder.loadGeneration = 1
        XCTAssertTrue(f.loader.load(holder, source: "holder.png", resolver: f.resolver))
        waitFor("the other visible picture pins its decode") { holder.raster?.image.image.width == 1024 }
        let held = try XCTUnwrap(holder.raster)
        XCTAssertEqual(f.loader.available(), 28 * 1024 * 1024)

        let entered = XCTestExpectation(description: "the worker reaches the budget-limited decode")
        let release = DispatchSemaphore(value: 0)
        let lock = NSLock()
        var starts = 0
        defer { release.signal() }
        f.loader.testBackend.testBeforeDecode = {
            let first = lock.withLock { starts += 1; return starts == 1 }
            if first {
                entered.fulfill()
                if release.wait(timeout: .now() + 5) == .timedOut {
                    XCTFail("The budget-limited decode was not released")
                }
            }
        }
        let scale = RasterLoader.displayScale(f.node)
        f.node.frame.size = CGSize(width: 3000 / scale, height: 3000 / scale)
        f.node.loadGeneration = 1
        XCTAssertTrue(f.loader.load(f.node, source: "large.png", resolver: f.resolver))
        guard XCTWaiter.wait(for: [entered], timeout: 5) == .completed else { return XCTFail("The worker never reached decode") }
        XCTAssertNil(f.node.raster)

        // The new full offer matches the admitted pixels, but the running request was budget-reduced
        f.node.frame.size = CGSize(width: 1164 / scale, height: 1164 / scale)
        f.loader.resized(f.node)
        release.signal()
        waitFor("the replanned decode lands", cap: 5) { f.node.raster?.image.image.width == 1164 }
        XCTAssertEqual(lock.withLock { starts }, 2, "The budget-limited request follows the ordinary replan")
        XCTAssertTrue(holder.raster === held, "The other visible picture keeps its pixels")
    }

    /// Cancelling a view before its header arrives kills its `Want` so the
    /// worker neither leaks a subscription nor keeps a live request.
    func testWantCancelsCleanlyWhenViewLeavesBeforeHeaderArrives() throws {
        let f = try makeFixture()
        defer { f.tearDown() }
        let png = try makePNG(width: 48, height: 32)
        let server = try PipelineHTTPServer(body: png, gated: true)
        defer { server.stop() }
        f.node.loadGeneration = 1
        let url = "http://127.0.0.1:\(server.port)/slow?\(UUID().uuidString)"
        XCTAssertTrue(f.loader.load(f.node, source: url, resolver: f.resolver))
        waitFor("HTTP request reached server") { server.requests.count == 1 }
        f.loader.cancel(f.node.id)
        server.open()
        waitFor("no leaked subscribers") { exact_raster_stats(f.loader.id).subscribers == 0 }
        XCTAssertNil(f.node.raster)
        XCTAssertEqual(f.loader.testWorkerRequests, 0)
        XCTAssertEqual(exact_raster_stats(f.loader.id).subscribers, 0)
    }

    /// `bootPass` submits zero requests on its own, while adopting a decode a
    /// worker already finished through `Want`.
    func testBootPassMakesZeroRequestsAndAdoptsReadyWorkerDecode() throws {
        let f = try makeFixture()
        defer { f.tearDown() }
        let bytes = try makePNG(width: 64, height: 32)
        try bytes.write(to: f.root.appendingPathComponent("boot-want.png"))
        f.node.loadGeneration = 1
        var asked = 0
        f.loader.testRequest = { _ in asked += 1; return (0, nil) }
        XCTAssertTrue(f.loader.load(f.node, source: "boot-want.png", resolver: f.resolver))
        f.loader.bootPass()
        XCTAssertEqual(asked, 0, "bootPass submits no requests")
        XCTAssertNil(f.node.raster)
        f.loader.cancel(f.node.id)
        f.loader.testRequest = nil

        // Without testRequest, a fresh source's worker decode finished via Want before bootPass paints immediately.
        try bytes.write(to: f.root.appendingPathComponent("boot-want-ready.png"))
        f.node.loadGeneration = 2
        XCTAssertTrue(f.loader.load(f.node, source: "boot-want-ready.png", resolver: f.resolver))
        let deadline = Date().addingTimeInterval(15)
        while !f.loader.testReady(f.node.id) && Date() < deadline { Thread.sleep(forTimeInterval: 0.002) }
        XCTAssertTrue(f.loader.testReady(f.node.id))
        f.loader.bootPass()
        XCTAssertNotNil(f.node.raster, "bootPass adopts the already-ready worker decode")
    }

    /// Complete-generation (OTA) assets are immutable: one header read across
    /// inspect + decode and reusable at rest, while non-bundle roots and `app:/`
    /// still recheck metadata and drop cold decodes at rest.
    func testCompleteGenerationAssetsSkipRecheckAndReuseAtRest() throws {
        let bytes = try makePNG(width: 96, height: 48)
        let f = try makeFixture(verified: ["hero.png": bytes])
        defer {
            AppFiles.learn(["roots": [String: String]()])
            f.tearDown()
        }
        let completeInput = try RasterInput.open("hero.png", resolver: f.resolver)
        XCTAssertFalse(completeInput.rechecksMetadata)
        XCTAssertTrue(completeInput.reusableAtRest)

        // Mutable non-bundle root and app:/ keep rechecksMetadata == true and reusableAtRest == false.
        let mutableRoot = f.root.appendingPathComponent("mutable")
        try FileManager.default.createDirectory(at: mutableRoot, withIntermediateDirectories: false)
        try bytes.write(to: mutableRoot.appendingPathComponent("hero.png"))
        let mutableResolver = AssetResolver(root: mutableRoot)
        let mutableInput = try RasterInput.open("hero.png", resolver: mutableResolver)
        XCTAssertTrue(mutableInput.rechecksMetadata)
        XCTAssertFalse(mutableInput.reusableAtRest)
        AppFiles.learn(["roots": ["data": mutableRoot.path]])
        let appInput = try RasterInput.open("app:/data/hero.png", resolver: mutableResolver)
        XCTAssertTrue(appInput.rechecksMetadata)
        XCTAssertFalse(appInput.reusableAtRest)

        // End-to-end: complete-generation load reads header once and stays reusable after trimCold().
        let readsBefore = RasterMetadata.testHeaderReads
        f.node.loadGeneration = 1
        XCTAssertTrue(f.loader.load(f.node, source: "hero.png", resolver: f.resolver))
        waitFor("complete asset decoded") { f.node.raster != nil }
        XCTAssertEqual(RasterMetadata.testHeaderReads - readsBefore, 1, "no redundant metadata recheck on decode")
        let first = ObjectIdentifier(try XCTUnwrap(f.node.raster?.image))
        f.loader.cancel(f.node.id); f.node.raster = nil
        f.loader.trimCold()
        XCTAssertEqual(exact_raster_stats(f.loader.id).cold_entries, 1, "complete asset survives trimCold at rest")
        f.node.loadGeneration = 2
        XCTAssertTrue(f.loader.load(f.node, source: "hero.png", resolver: f.resolver))
        waitFor("complete asset reused") { f.node.raster != nil }
        XCTAssertEqual(ObjectIdentifier(try XCTUnwrap(f.node.raster?.image)), first)
        XCTAssertEqual(f.loader.diagnostics["decoded"] as? Int, 1)
    }

    /// Response cache keeps bounded memory capacity; small remote and SWR
    /// responses stay in memory (including animated GIF and WebP), while large
    /// payloads spill to disk and clean up off the main thread.
    func testRemoteCacheMemoryInMemoryPayloadsAnimationsAndSpoolSpillover() throws {
        let usage = RasterInput.httpCacheUsage
        XCTAssertGreaterThan(usage["memoryCapacity"] ?? 0, 0, "responseCache has bounded memory capacity")
        XCTAssertEqual(usage["diskCapacity"], 64 * 1024 * 1024)

        let root = URL(fileURLWithPath: NSTemporaryDirectory())
            .appendingPathComponent("exact-remote-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: false)
        defer {
            RasterInput.testSpoolThreshold = nil
            RasterInput.testDidRemove = nil
            try? FileManager.default.removeItem(at: root)
        }
        let resolver = AssetResolver(root: root)

        // 1. Small remote PNG + SWR hit stay in memory without creating spool files.
        let png = try makePNG(width: 32, height: 24)
        let swrServer = try PipelineHTTPServer(body: png, cacheControl: "max-age=1, stale-while-revalidate=60", age: 5)
        defer { swrServer.stop() }
        var removedCount = 0
        let removeLock = NSLock()
        RasterInput.testDidRemove = { _ in removeLock.withLock { removedCount += 1 } }
        let swrURL = "http://127.0.0.1:\(swrServer.port)/small?\(UUID().uuidString)"
        do {
            let first = try RasterInput.open(swrURL, resolver: resolver)
            XCTAssertFalse(first.isSpooled, "small remote payload stays in memory")
            XCTAssertFalse(first.rechecksMetadata)
            XCTAssertTrue(first.reusableAtRest)
            XCTAssertEqual(try first.bytes(), png)
            XCTAssertEqual(try first.metadata().naturalSize, CGSize(width: 32, height: 24))
        }
        XCTAssertEqual(swrServer.requests.count, 1)
        do {
            let swr = try RasterInput.open(swrURL, resolver: resolver)
            XCTAssertFalse(swr.isSpooled, "small SWR hit stays in memory without spooling")
            XCTAssertEqual(try swr.bytes(), png)
        }
        waitFor("SWR triggered background revalidation") { swrServer.requests.count >= 2 }
        XCTAssertEqual(removeLock.withLock { removedCount }, 0)

        // 2. Animated GIF and animated WebP from in-memory remote inputs decode all frames.
        let gifBytes = try makeAnimatedGIF([(1, 0, 0), (0, 0, 1)])
        let gifServer = try PipelineHTTPServer(body: gifBytes, cacheControl: "no-store")
        defer { gifServer.stop() }
        let gifInput = try RasterInput.open("http://127.0.0.1:\(gifServer.port)/anim.gif?\(UUID().uuidString)", resolver: resolver)
        XCTAssertFalse(gifInput.isSpooled)
        let gifMeta = try gifInput.metadata()
        let gifImage = try gifInput.withBytes { bytes, file in
            XCTAssertNil(file, "in-memory input passes nil FileHandle")
            return try RasterImage.decode(bytes, metadata: gifMeta,
                plan: RasterDecodePlan(metadata: gifMeta, maxPixel: 16), charge: PipelineTestCharge(), file: file,
                recheckMetadata: gifInput.rechecksMetadata)
        }
        let gifAnim = try XCTUnwrap(gifImage.animation, "in-memory animated GIF carries RasterAnimation")
        XCTAssertEqual(gifAnim.count, 2)
        let gifFrames = try XCTUnwrap(gifAnim.frames())
        XCTAssertEqual(Array(try pixel(try XCTUnwrap(gifFrames.frame(0)), 8, 8).prefix(3)), [255, 0, 0])
        XCTAssertEqual(Array(try pixel(try XCTUnwrap(gifFrames.frame(1)), 8, 8).prefix(3)), [0, 0, 255])

        let webpURL = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
            .appendingPathComponent("../../../../apps/motion-gallery/assets/twice.webp").standardizedFileURL
        if let webpBytes = try? Data(contentsOf: webpURL) {
            let webpServer = try PipelineHTTPServer(body: webpBytes, cacheControl: "no-store")
            defer { webpServer.stop() }
            let webpInput = try RasterInput.open("http://127.0.0.1:\(webpServer.port)/twice.webp?\(UUID().uuidString)", resolver: resolver)
            XCTAssertFalse(webpInput.isSpooled)
            let webpMeta = try webpInput.metadata()
            let webpImage = try webpInput.withBytes { bytes, file in
                XCTAssertNil(file)
                return try RasterImage.decode(bytes, metadata: webpMeta,
                    plan: RasterDecodePlan(metadata: webpMeta, maxPixel: 48), charge: PipelineTestCharge(), file: file,
                    recheckMetadata: webpInput.rechecksMetadata)
            }
            let webpAnim = try XCTUnwrap(webpImage.animation, "in-memory animated WebP carries RasterAnimation")
            XCTAssertTrue(webpAnim.webp)
            XCTAssertEqual(webpAnim.count, 3)
            let webpFrames = try XCTUnwrap(webpAnim.frames())
            XCTAssertEqual(Array(try pixel(try XCTUnwrap(webpFrames.frame(1)), 4, 4).prefix(3)), [220, 38, 38])
        }

        // 3. Payloads above the spool threshold spill to disk and clean up off main.
        RasterInput.testSpoolThreshold = 64
        let bigPNG = try makePNG(width: 64, height: 64)
        XCTAssertGreaterThan(bigPNG.count, 64)
        let bigServer = try PipelineHTTPServer(body: bigPNG, cacheControl: "no-store")
        defer { bigServer.stop() }
        var spooled: RasterInput? = try RasterInput.open("http://127.0.0.1:\(bigServer.port)/big?\(UUID().uuidString)", resolver: resolver)
        let spoolPath = try XCTUnwrap(spooled).url.path
        XCTAssertTrue(try XCTUnwrap(spooled).isSpooled, "payload over threshold spills to a spool file")
        XCTAssertTrue(FileManager.default.fileExists(atPath: spoolPath))
        XCTAssertEqual(try XCTUnwrap(spooled).bytes(), bigPNG)
        let removed = expectation(description: "spooled file removed off main")
        RasterInput.testDidRemove = { url in
            XCTAssertFalse(Thread.isMainThread, "spool cleanup runs off main")
            if url.path == spoolPath {
                XCTAssertFalse(FileManager.default.fileExists(atPath: url.path))
                removed.fulfill()
            }
        }
        spooled = nil
        wait(for: [removed], timeout: 10)
    }

    /// Two views asking for the same missing `app:/` file share its failed source instead of
    /// retiring each other on every acquire, and load once the file arrives on disk.
    func testMissingAppFileSharesFailedSourceAcrossAcquiresUntilFileArrives() throws {
        let f = try makeFixture()
        let second = NodeView(id: 2, kind: "image", presenter: f.presenter)
        f.presenter.views[2] = second
        second.frame = CGRect(x: 0, y: 40, width: 80, height: 40)
        f.presenter.viewport.addSubview(second)
        defer {
            second.raster = nil
            AppFiles.learn(["roots": [String: String]()])
            f.tearDown()
        }
        AppFiles.learn(["roots": ["data": f.root.path]])
        let src = "app:/data/missing.png"

        f.node.loadGeneration = 1
        XCTAssertTrue(f.loader.load(f.node, source: src, resolver: f.resolver))
        waitFor("first view fails on missing app:/ file") { f.loader.testAnnounced.count == 1 }
        XCTAssertNotNil(f.loader.testAnnounced[0].failure)
        let firstReads = try XCTUnwrap(f.loader.diagnostics["metadataReads"] as? Int)
        XCTAssertEqual(firstReads, 1)

        // Second view acquires the same missing app:/ file: must share the failed source without evicting or re-reading.
        second.loadGeneration = 1
        XCTAssertTrue(f.loader.load(second, source: src, resolver: f.resolver))
        waitFor("second view hears failure from shared source") { f.loader.testAnnounced.count == 2 }
        XCTAssertNotNil(f.loader.testAnnounced[1].failure)
        XCTAssertEqual(f.loader.diagnostics["metadataReads"] as? Int, 1, "missing app:/ file must not re-inspect on second acquire")

        // Once the file arrives on disk, its new stamp evicts the failed source and decodes cleanly.
        try makePNG(width: 64, height: 32).write(to: f.root.appendingPathComponent("missing.png"))
        f.node.loadGeneration = 2
        XCTAssertTrue(f.loader.load(f.node, source: src, resolver: f.resolver))
        waitFor("newly written app:/ file decodes") { f.node.raster != nil }
        XCTAssertEqual(f.node.raster?.image.naturalSize, CGSize(width: 64, height: 32))
        XCTAssertEqual(f.loader.diagnostics["metadataReads"] as? Int, 2)
    }

    /// `RasterLoader.invalidate` drops cold decodes immediately and prevents held decodes
    /// from lingering cold when released.
    func testInvalidateRetiresColdAndHeldDecodes() throws {
        let f = try makeFixture()
        let second = NodeView(id: 2, kind: "image", presenter: f.presenter)
        f.presenter.views[2] = second
        #if os(macOS)
        let scale = f.window.backingScaleFactor
        #else
        let scale = f.window.screen.scale
        #endif
        f.node.frame = CGRect(x: 0, y: 0, width: 24 / scale, height: 12 / scale)
        second.frame = CGRect(x: 0, y: 40, width: 128 / scale, height: 64 / scale)
        f.presenter.viewport.addSubview(second)
        defer {
            second.raster = nil
            AppFiles.learn(["roots": [String: String]()])
            f.tearDown()
        }
        AppFiles.learn(["roots": ["data": f.root.path]])
        try makePNG(width: 128, height: 64).write(to: f.root.appendingPathComponent("photo.png"))
        let src = "app:/data/photo.png"

        f.node.loadGeneration = 1
        second.loadGeneration = 1
        XCTAssertTrue(f.loader.load(f.node, source: src, resolver: f.resolver))
        XCTAssertTrue(f.loader.load(second, source: src, resolver: f.resolver))
        waitFor("both sizes decode") { f.node.raster != nil && second.raster != nil }

        // Release view 1 so its decode becomes cold while view 2 stays live.
        f.loader.cancel(f.node.id); f.node.raster = nil
        XCTAssertEqual(exact_raster_stats(f.loader.id).cold_entries, 1)

        // Invalidating drops the cold entry immediately and unregisters the held entry too.
        f.loader.invalidate(src)
        XCTAssertEqual(exact_raster_stats(f.loader.id).cold_entries, 0, "invalidate drops cold decodes")

        f.loader.cancel(second.id); second.raster = nil
        XCTAssertEqual(exact_raster_stats(f.loader.id).cold_entries, 0, "invalidated held decode does not become cold on release")
    }

    #if os(macOS)
    /// macOS rest timer runs `ExactSession.rest()` once batches/scrolls go quiet and drops
    /// cold mutable-file decodes without needing memory pressure.
    func testMacRestSchedulerDropsColdMutableFileDecodesAfterQuietPeriod() throws {
        let session = ExactApp.shared.makeSession(label: "mac-rest-raster")
        let root = URL(fileURLWithPath: NSTemporaryDirectory())
            .appendingPathComponent("exact-mac-rest-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: false)
        defer {
            session.destroy()
            AppFiles.learn(["roots": [String: String]()])
            try? FileManager.default.removeItem(at: root)
        }
        AppFiles.learn(["roots": ["data": root.path]])
        try makePNG(width: 64, height: 32).write(to: root.appendingPathComponent("mutable.png"))
        session.presenter.restScheduler.delay = 0.05

        let resolver = AssetResolver(root: root)
        let loader = try XCTUnwrap(session.rasters as? RasterLoader)
        session.presenter.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "image"],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 64.0, "h": 32.0],
        ]))
        let node = try XCTUnwrap(session.presenter.views[1])
        node.loadGeneration = 1
        XCTAssertTrue(loader.load(node, source: "app:/data/mutable.png", resolver: resolver))
        waitFor("mutable app:/ image decodes") { node.raster != nil }

        loader.cancel(node.id); node.raster = nil
        XCTAssertEqual(exact_raster_stats(loader.id).cold_entries, 1)
        // Re-arm rest after batch activity and verify macOS rest clears the cold mutable decode.
        session.presenter.restScheduler.noteActivity(presenter: session.presenter)
        waitFor("macOS rest drops cold mutable-file decode") { exact_raster_stats(loader.id).cold_entries == 0 }
    }
    #endif
}

private final class PipelineTestCharge: RasterBackingCharge, @unchecked Sendable {}

/// Minimal loopback HTTP/1.1 fixture for remote payload and cancellation tests.
private final class PipelineHTTPServer: @unchecked Sendable {
    private let listener: Int32
    private let lock = NSLock()
    private var seen: [String] = []
    private let body: Data
    private let cacheControl: String
    private let age: Int
    private let gate: DispatchSemaphore?
    let port: UInt16
    var requests: [String] { lock.lock(); defer { lock.unlock() }; return seen }

    init(body: Data, cacheControl: String = "no-store", age: Int = 0, gated: Bool = false) throws {
        self.body = body; self.cacheControl = cacheControl; self.age = age
        gate = gated ? DispatchSemaphore(value: 0) : nil
        let fd = socket(AF_INET, SOCK_STREAM, 0)
        listener = fd
        guard fd >= 0 else { throw NSError(domain: "socket", code: 1) }
        var address = sockaddr_in()
        address.sin_len = UInt8(MemoryLayout<sockaddr_in>.size)
        address.sin_family = sa_family_t(AF_INET)
        address.sin_addr.s_addr = inet_addr("127.0.0.1")
        let bound = withUnsafePointer(to: &address) {
            $0.withMemoryRebound(to: sockaddr.self, capacity: 1) {
                bind(fd, $0, socklen_t(MemoryLayout<sockaddr_in>.size))
            }
        }
        guard bound == 0, listen(fd, 8) == 0 else { close(fd); throw NSError(domain: "listen", code: 1) }
        var length = socklen_t(MemoryLayout<sockaddr_in>.size)
        _ = withUnsafeMutablePointer(to: &address) {
            $0.withMemoryRebound(to: sockaddr.self, capacity: 1) { getsockname(fd, $0, &length) }
        }
        port = UInt16(bigEndian: address.sin_port)
        Thread.detachNewThread { [self] in
            while true {
                let client = accept(listener, nil, nil)
                if client < 0 { break }
                Thread.detachNewThread { [self] in respond(client); close(client) }
            }
        }
    }

    func open() { gate?.signal() }
    func stop() { gate?.signal(); shutdown(listener, SHUT_RDWR); close(listener) }

    private func respond(_ client: Int32) {
        var noPipe: Int32 = 1
        setsockopt(client, SOL_SOCKET, SO_NOSIGPIPE, &noPipe, socklen_t(MemoryLayout<Int32>.size))
        var buffer = [UInt8](repeating: 0, count: 4096), request = Data()
        while request.range(of: Data("\r\n\r\n".utf8)) == nil {
            let count = recv(client, &buffer, buffer.count, 0)
            if count <= 0 { return }
            request.append(contentsOf: buffer.prefix(count))
        }
        let text = String(decoding: request, as: UTF8.self)
        lock.lock(); seen.append(text); lock.unlock()
        if let gate { _ = gate.wait(timeout: .now() + 10) }
        let date = DateFormatter()
        date.locale = Locale(identifier: "en_US_POSIX")
        date.timeZone = TimeZone(secondsFromGMT: 0)
        date.dateFormat = "EEE, dd MMM yyyy HH:mm:ss 'GMT'"
        let ageLine = age > 0 ? "Age: \(age)\r\n" : ""
        let header = "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nCache-Control: \(cacheControl)\r\n\(ageLine)Date: \(date.string(from: Date()))\r\nETag: \"v1\"\r\nContent-Length: \(body.count)\r\nConnection: close\r\n\r\n"
        let response = Data(header.utf8) + body
        response.withUnsafeBytes { bytes in
            var offset = 0
            while offset < bytes.count {
                let sent = send(client, bytes.baseAddress!.advanced(by: offset), bytes.count - offset, 0)
                if sent <= 0 { break }
                offset += sent
            }
        }
    }
}
