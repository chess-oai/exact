#if os(macOS)
import AppKit
import ImageIO
import XCTest
import Darwin
import CExact
@testable import ExactKit
@testable import ExactImages

final class RasterPriorityTests: XCTestCase {
    func testRasterOrderScoringBandsAndTaskPriority() {
        let vp = CGRect(x: 0, y: 0, width: 400, height: 800)

        let fill = RasterOrder.score(box: CGRect(x: 0, y: 0, width: 400, height: 500), port: vp, windowBounds: vp, travel: .zero, fillsScreen: true)
        let center = RasterOrder.score(box: CGRect(x: 150, y: 350, width: 100, height: 100), port: vp, windowBounds: vp, travel: .zero)
        let edge = RasterOrder.score(box: CGRect(x: 0, y: 0, width: 100, height: 100), port: vp, windowBounds: vp, travel: .zero)
        XCTAssertTrue(fill.onScreen && center.onScreen && edge.onScreen)
        XCTAssertEqual(fill.rank, RasterOrder.fillsScreenRank)
        XCTAssertLessThan(fill, center)
        XCTAssertLessThan(center, edge)
        XCTAssertEqual(fill.taskPriority, URLSessionTask.highPriority)
        XCTAssertEqual(center.taskPriority, 0.75)

        // Scrolling toward larger y (travel.dy > 0): below is ahead (Band 1), above is behind (Band 2).
        let below = RasterOrder.score(box: CGRect(x: 0, y: 800, width: 100, height: 100), port: vp, windowBounds: vp, travel: CGVector(dx: 0, dy: 50))
        let farBelow = RasterOrder.score(box: CGRect(x: 0, y: 1200, width: 100, height: 100), port: vp, windowBounds: vp, travel: CGVector(dx: 0, dy: 50))
        let above = RasterOrder.score(box: CGRect(x: 0, y: -100, width: 100, height: 100), port: vp, windowBounds: vp, travel: CGVector(dx: 0, dy: 50))
        XCTAssertFalse(below.onScreen || farBelow.onScreen || above.onScreen)
        XCTAssertTrue(below.rank >= RasterOrder.aheadBase && below.rank < RasterOrder.behindBase)
        XCTAssertTrue(above.rank >= RasterOrder.behindBase && above.rank < RasterOrder.unplacedRank)
        XCTAssertLessThan(edge, below)
        XCTAssertLessThan(below, farBelow)
        XCTAssertLessThan(farBelow, above)
        XCTAssertLessThan(above, .unplaced)
        XCTAssertEqual(below.taskPriority, URLSessionTask.defaultPriority)
        XCTAssertEqual(above.taskPriority, 0.25)
        XCTAssertEqual(RasterOrder.unplaced.taskPriority, URLSessionTask.lowPriority)

        // Reversed scroll flips ahead and behind.
        let aboveUp = RasterOrder.score(box: CGRect(x: 0, y: -100, width: 100, height: 100), port: vp, windowBounds: vp, travel: CGVector(dx: 0, dy: -50))
        let belowUp = RasterOrder.score(box: CGRect(x: 0, y: 800, width: 100, height: 100), port: vp, windowBounds: vp, travel: CGVector(dx: 0, dy: -50))
        XCTAssertLessThan(aboveUp, belowUp)
    }

    func testInspectOnePicksViewportOrderBeforeCreationOrder() throws {
        let (root, resolver, presenter, scroller, document, loader, window) = try scrollFixture()
        defer {
            loader.shutdown(); window.close()
            try? FileManager.default.removeItem(at: root)
            withExtendedLifetime(presenter) {}
        }
        // Use an isolated backend not registered on RasterWorkers so inspectOne runs deterministically.
        let backend = RasterBackend(id: loader.id)
        defer { backend.reset(stop: true) }

        let specs: [(UInt32, String, CGFloat)] = [
            (1, "behind.png", 50),
            (2, "far-ahead.png", 1200),
            (3, "near-ahead.png", 760),
            (4, "visible.png", 560),
        ]
        var nodes: [NodeView] = []
        for (id, name, y) in specs {
            try png(root, name, width: 32, height: 32, identity: Int(id))
            let node = NodeView(id: id, kind: "image", presenter: presenter)
            node.frame = NSRect(x: 110, y: y, width: 100, height: 80)
            presenter.views[id] = node
            document.addSubview(node)
            nodes.append(node)
        }
        // Record baseline at y=0, then scroll to y=500 so travel points toward higher y.
        _ = loader.viewOrder(nodes[0])
        scroller.contentView.scroll(to: NSPoint(x: 0, y: 500))
        scroller.reflectScrolledClipView(scroller.contentView)

        var sources: [RasterSource] = []
        for (node, (_, name, _)) in zip(nodes, specs) {
            let order = loader.viewOrder(node)
            guard case .source(let source, _) = backend.acquire(name, resolver: resolver, order: order) else {
                XCTFail("failed to acquire \(name)"); return
            }
            sources.append(source)
        }
        var inspected: [String] = []
        for _ in 0..<specs.count {
            XCTAssertTrue(backend.inspectOne())
            let newlyReady = sources.filter { backend.metadata($0).0 != nil && !inspected.contains($0.name) }
            XCTAssertEqual(newlyReady.count, 1)
            inspected.append(newlyReady[0].name)
        }
        XCTAssertEqual(inspected, ["visible.png", "near-ahead.png", "far-ahead.png", "behind.png"])

        // Dynamic reprioritization moves a later-created source ahead of an older behind source.
        try png(root, "older.png", width: 32, height: 32, identity: 10)
        try png(root, "newer.png", width: 32, height: 32, identity: 11)
        let behindOrder = RasterOrder(priority: 1, rank: RasterOrder.behindBase + 100, urgent: false)
        guard case .source(let older, _) = backend.acquire("older.png", resolver: resolver, order: behindOrder),
              case .source(let newer, _) = backend.acquire("newer.png", resolver: resolver, order: behindOrder) else {
            XCTFail("acquire failed"); return
        }
        backend.updateOrders([(newer, RasterOrder(priority: 0, rank: 10, urgent: false))])
        XCTAssertTrue(backend.inspectOne())
        XCTAssertNotNil(backend.metadata(newer).0, "promoted source inspected first")
        XCTAssertNil(backend.metadata(older).0)
        XCTAssertTrue(backend.inspectOne())
        XCTAssertNotNil(backend.metadata(older).0)
        withExtendedLifetime((sources, older, newer)) {}
    }

    func testURLSessionTaskPriorityMapsBandsAndUpdatesDynamicallyOnScroll() throws {
        let (root, resolver, presenter, scroller, document, loader, window) = try scrollFixture()
        let server = try GatedRasterHTTP()
        defer {
            server.releaseAll()
            loader.shutdown(); presenter.views.values.forEach { $0.raster = nil }; window.close()
            server.stop()
            try? FileManager.default.removeItem(at: root)
        }

        let behindNode = NodeView(id: 1, kind: "image", presenter: presenter)
        let visibleNode = NodeView(id: 2, kind: "image", presenter: presenter)
        let aheadNode = NodeView(id: 3, kind: "image", presenter: presenter)
        behindNode.frame = NSRect(x: 10, y: 100, width: 60, height: 50)
        visibleNode.frame = NSRect(x: 10, y: 560, width: 60, height: 50)
        aheadNode.frame = NSRect(x: 10, y: 920, width: 60, height: 50)
        for node in [behindNode, visibleNode, aheadNode] {
            node.loadGeneration = 1
            presenter.views[node.id] = node
            document.addSubview(node)
        }
        // Baseline at y=0, then scroll to y=500 so travel points toward higher y.
        _ = loader.viewOrder(behindNode)
        scroller.contentView.scroll(to: NSPoint(x: 0, y: 500))
        scroller.reflectScrolledClipView(scroller.contentView)

        let behindURL = URL(string: "\(server.origin)/behind.png")!
        let visibleURL = URL(string: "\(server.origin)/visible.png")!
        let aheadURL = URL(string: "\(server.origin)/ahead.png")!
        XCTAssertTrue(loader.load(behindNode, source: behindURL.absoluteString, resolver: resolver))
        XCTAssertTrue(loader.load(visibleNode, source: visibleURL.absoluteString, resolver: resolver))
        XCTAssertTrue(loader.load(aheadNode, source: aheadURL.absoluteString, resolver: resolver))

        settle { server.arrivedCount == 3 }
        XCTAssertEqual(RasterInput.testTaskPriority(for: visibleURL), 0.75)
        XCTAssertEqual(RasterInput.testTaskPriority(for: aheadURL), URLSessionTask.defaultPriority)
        XCTAssertEqual(RasterInput.testTaskPriority(for: behindURL), 0.25)

        // Scroll forward to y=900: aheadNode enters viewport, visibleNode moves behind travel.
        scroller.contentView.scroll(to: NSPoint(x: 0, y: 900))
        scroller.reflectScrolledClipView(scroller.contentView)
        XCTAssertEqual(RasterInput.testTaskPriority(for: aheadURL), 0.75)
        XCTAssertEqual(RasterInput.testTaskPriority(for: visibleURL), 0.25)

        // Growing aheadNode on screen to fill the window promotes it to highPriority.
        aheadNode.frame = NSRect(x: 0, y: 900, width: 320, height: 200)
        loader.resized(aheadNode)
        XCTAssertEqual(RasterInput.testTaskPriority(for: aheadURL), URLSessionTask.highPriority)

        // Cancelling the sole user of behindURL cancels its active download.
        loader.cancel(behindNode.id)
        settle { RasterInput.testTaskPriority(for: behindURL) == nil }

        server.releaseAll()
        settle { aheadNode.raster != nil && visibleNode.raster != nil }
    }

    func testExactRasterReceivesViewportRankAndReprioritizesQueuedDemandOnScroll() throws {
        let (root, resolver, presenter, scroller, document, loader, window) = try scrollFixture()
        var dummyRequests: [UInt64] = []
        defer {
            loader.testRequest = nil
            for req in dummyRequests { exact_raster_cancel(loader.id, req) }
            loader.shutdown(); presenter.views.values.forEach { $0.raster = nil }; window.close()
            try? FileManager.default.removeItem(at: root)
        }
        try png(root, "filler.png", width: 32, height: 32, identity: 99)
        let fillerNode = NodeView(id: 99, kind: "image", presenter: presenter)
        fillerNode.frame = NSRect(x: 0, y: 500, width: 32, height: 32)
        fillerNode.loadGeneration = 1
        presenter.views[99] = fillerNode
        document.addSubview(fillerNode)
        XCTAssertTrue(loader.load(fillerNode, source: "filler.png", resolver: resolver))
        settle { fillerNode.raster != nil }
        guard case .source(let fillerSource, _) = loader.testBackend.acquire("filler.png", resolver: resolver) else {
            XCTFail("failed to acquire filler source"); return
        }
        defer { loader.testBackend.release(fillerSource.id) }
        let fillerMeta = try XCTUnwrap(loader.testBackend.metadata(fillerSource).0)

        // Occupy all 8 delivery cells on this session so subsequent demands stay Queued (status == 1)
        // without racing RasterWorkers.
        for i in 1...RasterWorkers.deliveryCells {
            let plan = try RasterDecodePlan(metadata: fillerMeta, maxPixel: i * 2, variant: RasterVariant.own8)
            var d = ExactRasterDemand()
            d.view = UInt64(9000 + i); d.view_generation = 1
            d.source = fillerSource.id; d.generation = fillerSource.id
            d.width = UInt32(plan.width); d.height = UInt32(plan.height)
            d.natural_width = UInt32(fillerMeta.naturalSize.width); d.natural_height = UInt32(fillerMeta.naturalSize.height)
            d.encoded_bytes = UInt64(fillerMeta.encodedBytes); d.header_bytes = UInt64(fillerMeta.headerBytes)
            d.stride = UInt64(plan.stride); d.scratch_bytes = UInt64(plan.scratchBytes)
            d.priority = 0; d.variant = plan.variant; d.rank = 0
            let req = exact_raster_request(loader.id, d)
            XCTAssertNotEqual(req, 0)
            dummyRequests.append(req)
        }
        settle { Int(exact_raster_stats(loader.id).delivery_cells) == RasterWorkers.deliveryCells }

        // Place behind, visible, and ahead views in the scrolled document (y=0 -> 500).
        let behindNode = NodeView(id: 1, kind: "image", presenter: presenter)
        let visibleNode = NodeView(id: 2, kind: "image", presenter: presenter)
        let aheadNode = NodeView(id: 3, kind: "image", presenter: presenter)
        behindNode.frame = NSRect(x: 10, y: 50, width: 40, height: 40)
        visibleNode.frame = NSRect(x: 10, y: 560, width: 40, height: 40)
        aheadNode.frame = NSRect(x: 10, y: 920, width: 40, height: 40)
        for (node, name) in [(behindNode, "q-behind.png"), (visibleNode, "q-visible.png"), (aheadNode, "q-ahead.png")] {
            try png(root, name, width: 32, height: 32, identity: Int(node.id))
            node.loadGeneration = 1
            presenter.views[node.id] = node
            document.addSubview(node)
        }
        _ = loader.viewOrder(behindNode)
        scroller.contentView.scroll(to: NSPoint(x: 0, y: 500))
        scroller.reflectScrolledClipView(scroller.contentView)

        // Record also whether the backend's order says on screen when the core sees the demand: the first show counts by it
        var recorded: [(demand: ExactRasterDemand, request: UInt64, backendOnScreen: Bool)] = []
        loader.testRequest = { [unowned loader] demand in
            let source = loader.interests[UInt32(demand.view)]?.source
            let backendOnScreen = loader.testBackend.lock.withLock { source?.order.onScreen == true }
            let req = exact_raster_request(loader.id, demand)
            recorded.append((demand, req, backendOnScreen))
            return (req, nil)
        }
        XCTAssertTrue(loader.load(behindNode, source: "q-behind.png", resolver: resolver))
        XCTAssertTrue(loader.load(aheadNode, source: "q-ahead.png", resolver: resolver))
        XCTAssertTrue(loader.load(visibleNode, source: "q-visible.png", resolver: resolver))

        settle { recorded.count == 3 }
        let initialByView = Dictionary(uniqueKeysWithValues: recorded.map { ($0.demand.view, $0) })
        let dVisible = try XCTUnwrap(initialByView[2])
        let dAhead = try XCTUnwrap(initialByView[3])
        let dBehind = try XCTUnwrap(initialByView[1])
        XCTAssertEqual(dVisible.demand.priority, 0)
        XCTAssertLessThanOrEqual(dVisible.demand.rank, RasterOrder.onScreenMax)
        XCTAssertEqual(dAhead.demand.priority, 1)
        XCTAssertTrue(dAhead.demand.rank >= RasterOrder.aheadBase && dAhead.demand.rank < RasterOrder.behindBase)
        XCTAssertEqual(dBehind.demand.priority, 1)
        XCTAssertTrue(dBehind.demand.rank >= RasterOrder.behindBase && dBehind.demand.rank < RasterOrder.unplacedRank)
        XCTAssertEqual(exact_raster_status(loader.id, dAhead.request), 1, "held queued while delivery cells are full")

        // Scroll aheadNode onto the screen: loader re-requests in place with priority 0 and same RequestId.
        scroller.contentView.scroll(to: NSPoint(x: 0, y: 900))
        scroller.reflectScrolledClipView(scroller.contentView)
        let promoted = try XCTUnwrap(recorded.last { $0.demand.view == 3 })
        XCTAssertEqual(promoted.request, dAhead.request, "in-place update preserves request id")
        XCTAssertEqual(promoted.demand.priority, 0)
        XCTAssertLessThanOrEqual(promoted.demand.rank, RasterOrder.onScreenMax)
        XCTAssertTrue(promoted.backendOnScreen, "the backend's order says on screen when the core sees the new priority")

        // Release delivery cells so all queued images finish decoding cleanly.
        for req in dummyRequests { exact_raster_cancel(loader.id, req) }
        dummyRequests.removeAll()
        settle { behindNode.raster != nil && visibleNode.raster != nil && aheadNode.raster != nil }
    }

    func testWantHandoffCarriesViewportRankAndRefreshesOnScrollBeforeHeader() throws {
        let (root, resolver, presenter, scroller, document, loader, window) = try scrollFixture()
        let server = try GatedRasterHTTP()
        defer {
            server.releaseAll()
            loader.shutdown(); presenter.views.values.forEach { $0.raster = nil }; window.close()
            server.stop()
            try? FileManager.default.removeItem(at: root)
        }
        // Unit check: isolated backend submits Want directly with updated viewport priority & rank.
        try png(root, "direct-rank.png", width: 32, height: 32, identity: 77)
        let backend = RasterBackend(id: loader.id)
        defer { backend.reset(stop: true) }
        let initialOrder = RasterOrder(priority: 1, rank: RasterOrder.aheadBase + 420, urgent: false)
        let promotedOrder = RasterOrder(priority: 0, rank: 12, urgent: false)
        let want = RasterWant(RasterWantSnapshot(
            viewID: 77,
            generation: 1,
            boundsSize: CGSize(width: 40, height: 40),
            hasDestination: true,
            displayScale: 1,
            objectFit: "fill",
            imageRendering: nil,
            isButtonRaster: false,
            mayShow: initialOrder.onScreen,
            rank: initialOrder.rank,
            allowsHDR: false
        ))
        guard case .source(let source, let registered) = backend.acquire("direct-rank.png", resolver: resolver, order: initialOrder, want: want) else {
            XCTFail("acquire failed"); return
        }
        XCTAssertTrue(registered)
        want.updateOrder(promotedOrder)
        XCTAssertTrue(backend.inspectOne())
        guard case .completed(let outcome) = want.poll() else {
            XCTFail("expected worker Want handoff to complete"); return
        }
        XCTAssertNotEqual(outcome.request, 0)
        XCTAssertEqual(outcome.demand.priority, 0)
        XCTAssertEqual(outcome.demand.rank, 12)
        exact_raster_cancel(loader.id, outcome.request)
        backend.release(source.id)

        // End-to-end: scrolling a remote view on screen while its HTTP download is in flight
        // refreshes its pending Want order and completes via worker handoff without an extra hop.
        let aheadNode = NodeView(id: 5, kind: "image", presenter: presenter)
        aheadNode.frame = NSRect(x: 10, y: 920, width: 60, height: 50)
        aheadNode.loadGeneration = 1
        presenter.views[aheadNode.id] = aheadNode
        document.addSubview(aheadNode)
        _ = loader.viewOrder(aheadNode)
        scroller.contentView.scroll(to: NSPoint(x: 0, y: 500))
        scroller.reflectScrolledClipView(scroller.contentView)

        let url = "\(server.origin)/want-scroll.png"
        XCTAssertTrue(loader.load(aheadNode, source: url, resolver: resolver))
        settle { server.arrivedCount == 1 }
        scroller.contentView.scroll(to: NSPoint(x: 0, y: 900))
        scroller.reflectScrolledClipView(scroller.contentView)
        XCTAssertEqual(RasterInput.testTaskPriority(for: URL(string: url)!), 0.75)
        server.releaseAll()
        settle { aheadNode.raster != nil }
        XCTAssertEqual(loader.testWorkerRequests, 1, "worker Want handoff submitted decode directly")
    }

    private func png(_ root: URL, _ name: String, width: Int, height: Int, identity: Int) throws {
        let context = try XCTUnwrap(CGContext(data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: width * 4,
            space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        context.setFillColor(CGColor(colorSpace: CGColorSpace(name: CGColorSpace.sRGB)!,
            components: [CGFloat(identity & 255) / 255, 0.4, 0.6, 1])!)
        context.fill(CGRect(x: 0, y: 0, width: width, height: height))
        let image = try XCTUnwrap(context.makeImage())
        let destination = try XCTUnwrap(CGImageDestinationCreateWithURL(root.appendingPathComponent(name) as CFURL, "public.png" as CFString, 1, nil))
        CGImageDestinationAddImage(destination, image, nil)
        XCTAssertTrue(CGImageDestinationFinalize(destination))
    }

    private func settle(file: StaticString = #file, line: UInt = #line, _ predicate: () -> Bool) {
        let hang = Date(timeIntervalSinceNow: 60)
        while !predicate() && Date() < hang { RunLoop.main.run(mode: .default, before: Date(timeIntervalSinceNow: 0.01)) }
        XCTAssertTrue(predicate(), file: file, line: line)
    }

    private func scrollFixture() throws -> (URL, AssetResolver, Presenter, NSScrollView, NSView, RasterLoader, NSWindow) {
        _ = NSApplication.shared
        let root = URL(fileURLWithPath: NSTemporaryDirectory()).appendingPathComponent("exact-raster-priority-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: false)
        let presenter = Presenter()
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 320, height: 200), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = presenter.viewport
        let scroller = NSScrollView(frame: NSRect(x: 0, y: 0, width: 320, height: 200))
        let document = NSView(frame: NSRect(x: 0, y: 0, width: 320, height: 2000))
        scroller.documentView = document
        scroller.contentView.postsBoundsChangedNotifications = true
        presenter.viewport.addSubview(scroller)
        return (root, AssetResolver(root: root), presenter, scroller, document, RasterLoader(budget: 32 * 1024 * 1024), window)
    }
}

/// Loopback HTTP/1.1 server that holds every response until `releaseAll()` is called.
private final class GatedRasterHTTP: @unchecked Sendable {
    private let listener: Int32
    private let lock = NSLock()
    private var arrived: [String] = []
    private var gates: [DispatchSemaphore] = []
    private var released = false
    let origin: String
    var arrivedCount: Int { lock.lock(); defer { lock.unlock() }; return arrived.count }

    private static let picture: Data = {
        let context = CGContext(data: nil, width: 6, height: 4, bitsPerComponent: 8, bytesPerRow: 24,
                                space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
        context.setFillColor(red: 0.2, green: 0.4, blue: 0.6, alpha: 1); context.fill(CGRect(x: 0, y: 0, width: 6, height: 4))
        let data = NSMutableData()
        let destination = CGImageDestinationCreateWithData(data, "public.png" as CFString, 1, nil)!
        CGImageDestinationAddImage(destination, context.makeImage()!, nil); CGImageDestinationFinalize(destination)
        return data as Data
    }()

    init() throws {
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
        origin = "http://127.0.0.1:\(UInt16(bigEndian: address.sin_port))/\(UUID().uuidString)"
        Thread.detachNewThread { [self] in
            while true {
                let client = accept(listener, nil, nil)
                if client < 0 { break }
                Thread.detachNewThread { [self] in respond(client); close(client) }
            }
        }
    }

    func releaseAll() {
        lock.lock()
        released = true
        let pending = gates
        gates.removeAll()
        lock.unlock()
        pending.forEach { $0.signal() }
    }

    private func respond(_ client: Int32) {
        var noPipe: Int32 = 1
        setsockopt(client, SOL_SOCKET, SO_NOSIGPIPE, &noPipe, socklen_t(MemoryLayout<Int32>.size))
        var buffer = [UInt8](repeating: 0, count: 4096), request = Data()
        while request.range(of: Data("\r\n\r\n".utf8)) == nil {
            let count = recv(client, &buffer, buffer.count, 0)
            if count <= 0 { return }
            request.append(contentsOf: buffer.prefix(count))
        }
        let path = String(decoding: request, as: UTF8.self).split(separator: " ").dropFirst().first.map(String.init) ?? "/"
        let gate = DispatchSemaphore(value: 0)
        lock.lock()
        arrived.append(path)
        let shouldWait = !released
        if shouldWait { gates.append(gate) }
        lock.unlock()
        if shouldWait { gate.wait() }
        let body = Self.picture
        let response = Data("HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nCache-Control: no-store\r\nContent-Length: \(body.count)\r\nConnection: close\r\n\r\n".utf8) + body
        response.withUnsafeBytes { bytes in
            var offset = 0
            while offset < bytes.count {
                let sent = send(client, bytes.baseAddress!.advanced(by: offset), bytes.count - offset, 0)
                if sent <= 0 { break }; offset += sent
            }
        }
    }

    func stop() { releaseAll(); shutdown(listener, SHUT_RDWR); close(listener) }
}
#endif
