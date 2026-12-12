#if os(iOS)
import UIKit
import XCTest
import CExact
@testable import ExactKit
@testable import ExactImages
@testable import ExactSvg

/// LLP 1145 D6 on iOS: the pictures a batch affects take the results ready
/// for them, and a picture still decoding lands in a later frame, except in a
/// window's first frame (LLP 1011 §4, "A window's first show").
final class RasterRevealIOSTests: XCTestCase {
    /// Counts the screen's frames and records the first in which the picture shows.
    private final class Frames: NSObject {
        private(set) var count = 0
        private(set) var shown: Int?
        private let shows: () -> Bool
        private var link: CADisplayLink?
        init(_ screen: UIScreen, until shows: @escaping () -> Bool) {
            self.shows = shows
            super.init()
            link = screen.displayLink(withTarget: self, selector: #selector(tick))
            link?.add(to: .main, forMode: .common)
        }
        @objc private func tick(_: CADisplayLink) {
            count += 1
            if shown == nil, shows() { shown = count }
        }
        func stop() { link?.invalidate() }
    }

    private func makeAppPNG(in dir: URL, name: String, width: Int, height: Int) throws -> String {
        let url = dir.appendingPathComponent(name)
        let format = UIGraphicsImageRendererFormat()
        format.scale = 1
        let data = UIGraphicsImageRenderer(size: CGSize(width: width, height: height), format: format).pngData { ctx in
            UIColor.systemTeal.setFill()
            ctx.fill(CGRect(x: 0, y: 0, width: width, height: height))
        }
        try data.write(to: url)
        AppFiles.learn(["roots": ["tmp": dir.path]])
        return "app:/tmp/\(name)"
    }

    private func show(_ presenter: Presenter, in scene: UIWindowScene) -> UIWindow {
        let window = UIWindow(windowScene: scene)
        let controller = UIViewController()
        window.rootViewController = controller
        window.makeKeyAndVisible()
        presenter.viewport.frame = window.bounds
        controller.view.addSubview(presenter.viewport)
        return window
    }

    private func mountBatch(id: UInt32, source: String, size: Int, y: Double = 8) -> Batch {
        wireBatch([
            ["op": "create", "id": id, "kind": "image", "props": ["imageSource": source], "style": ["width": "\(size)px", "height": "\(size)px"]],
            ["op": "roots", "ids": [id]],
            ["op": "frame", "id": id, "x": 8.0, "y": y, "w": Double(size), "h": Double(size)],
        ])
    }

    func testTakeReadyPixelsReturnsImmediatelyWhenNoDeliveryWaits() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "hosted test app required") }
        ExactImages.install()
        let session = ExactApp.shared.makeSession(label: "d6-ready-pixels-noop")
        let presenter = session.presenter
        let window = show(presenter, in: scene)
        defer { session.destroy(); window.isHidden = true }
        let loader = try XCTUnwrap(session.rasters as? RasterLoader)

        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("d6-noop-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }
        let appPath = try makeAppPNG(in: dir, name: "settled-\(UUID().uuidString).png", width: 32, height: 32)

        session.applyNow(mountBatch(id: 30, source: appPath, size: 32))
        waitFor("settled image delivered") { presenter.views[30]?.raster != nil }
        let root = try XCTUnwrap(presenter.views[30])

        let before = loader.reveal.testReadyPixelScans
        for _ in 0..<10 {
            loader.takeReadyPixels(under: root)
        }
        XCTAssertEqual(loader.reveal.testReadyPixelScans, before,
                       "takeReadyPixels(under:) must return immediately without scanning interests when no delivery waits")
    }

    /// The batch shows while the picture is still decoding. A later frame shows its pixels.
    func testAColdPictureABatchShowsLandsInALaterFrame() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "hosted test app required") }
        ExactImages.install()
        let session = ExactApp.shared.makeSession(label: "picture-lateness")
        let presenter = session.presenter
        let window = show(presenter, in: scene)
        let frames = Frames(window.screen) { presenter.views[40]?.imageContentLayer?.contents != nil }
        defer { frames.stop(); session.destroy(); window.isHidden = true }

        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("lateness-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }
        let appPath = try makeAppPNG(in: dir, name: "cold-\(UUID().uuidString).png", width: 64, height: 64)

        let loader = try XCTUnwrap(session.rasters as? RasterLoader)
        let lastFrameWhilePending: Int
        do {
            let decodeStarted = XCTestExpectation(description: "the worker reaches ImageIO")
            let releaseDecode = DispatchGroup()
            releaseDecode.enter()
            defer { releaseDecode.leave() }
            loader.testBackend.testBeforeDecode = {
                decodeStarted.fulfill()
                if releaseDecode.wait(timeout: .now() + 30) == .timedOut {
                    XCTFail("The cold picture's decode was still held after 30 seconds")
                }
            }

            let frameBeforeApply = frames.count
            session.applyNow(mountBatch(id: 40, source: appPath, size: 48))
            let view = try XCTUnwrap(presenter.views[40])
            XCTAssertNil(view.imageContentLayer?.contents, "the batch applies while the worker is held")
            wait(for: [decodeStarted], timeout: 30)
            waitFor("a frame while the decode is held") { frames.count > frameBeforeApply }
            XCTAssertNil(frames.shown, "the first frame advances without the picture")
            lastFrameWhilePending = frames.count
        }

        waitFor("the pixels land") { frames.shown != nil }
        let shown = try XCTUnwrap(frames.shown)
        XCTAssertGreaterThan(shown, lastFrameWhilePending)
    }

    /// Holds each decode of a loader at ImageIO, after recording the QoS it runs at,
    /// until `release()`.
    private final class HeldDecodes: @unchecked Sendable {
        private let lock = NSLock()
        private let gate = DispatchGroup()
        private var released = false
        private var seen: qos_class_t?
        /// Signalled as each decode reaches ImageIO.
        let started = DispatchSemaphore(value: 0)
        var qos: qos_class_t? { lock.withLock { seen } }

        init(_ loader: RasterLoader) {
            gate.enter()
            loader.testBackend.testBeforeDecode = { [self] in
                lock.withLock { seen = qos_class_self() }
                started.signal()
                if gate.wait(timeout: .now() + 30) == .timedOut { XCTFail("A picture's decode was still held after 30 seconds") }
            }
        }
        func release() { lock.withLock { if !released { released = true; gate.leave() } } }
    }

    /// A new folder, with an `assets` folder in it, for a test's pictures; removed when the test ends.
    private func pictureFolder(_ label: String) throws -> URL {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("\(label)-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: dir.appendingPathComponent("assets"), withIntermediateDirectories: true)
        addTeardownBlock { try? FileManager.default.removeItem(at: dir) }
        return dir
    }

    /// A session in a shown window, its decodes held, whose app's assets hold the
    /// `first-show` fixture's picture.
    private func firstShowSession(_ label: String, in scene: UIWindowScene) throws -> (ExactSession, UIWindow, RasterLoader, HeldDecodes) {
        let app = ExactApp.shared
        let dir = try pictureFolder(label)
        _ = try makeAppPNG(in: dir.appendingPathComponent("assets"), name: "first-show.png", width: 64, height: 64)
        let assetRoot = app.assetRoot
        app.assetRoot = dir
        addTeardownBlock { app.assetRoot = assetRoot }
        ExactImages.install()
        let session = app.makeSession(label: label)
        let window = show(session.presenter, in: scene)
        let loader = try XCTUnwrap(session.rasters as? RasterLoader)
        let held = HeldDecodes(loader)
        addTeardownBlock { held.release(); session.destroy(); window.isHidden = true }
        return (session, window, loader, held)
    }

    /// A session's first boot applies while a worker decodes its picture: the boot
    /// waits for the decode, which runs at the main thread's QoS, and the picture is on
    /// its layer when the boot returns, in the boot's own transaction.
    func testAnAppliedFirstBootShowsThePictureAWorkerIsDecoding() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "hosted test app required") }
        let (session, window, loader, held) = try firstShowSession("first-show-boot", in: scene)
        // Hold the boot's end until the worker has counted the decode, then let the decode end as the wait starts
        loader.testBackend.testFirstShowWaits = {
            XCTAssertEqual(held.started.wait(timeout: .now() + 30), .success, "the worker reaches ImageIO during the boot")
            held.release()
        }

        XCTAssertNil(session.boot(plan: try fixturePlan("FIRST_SHOW"), size: window.bounds.size).error)

        let picture = try XCTUnwrap(session.presenter.views.values.first { $0.props["testId"] == "picture" })
        XCTAssertNotNil(picture.imageContentLayer?.contents, "the picture is on its layer in the boot's own transaction")
        XCTAssertEqual(held.qos, qos_class_main(), "the main thread waits on a decode at its own QoS")
    }

    /// A session's first boot applies while a decode runs that does not end during the
    /// wait: the wait ends at its bound, the boot returns without the picture, and the
    /// picture lands once the decode ends.
    func testAFirstBootStopsWaitingForADecodeAtTheBound() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "hosted test app required") }
        let (session, window, loader, held) = try firstShowSession("first-show-bound", in: scene)
        loader.testBackend.testFirstShowWaits = {
            XCTAssertEqual(held.started.wait(timeout: .now() + 30), .success, "the worker reaches ImageIO during the boot")
        }

        XCTAssertNil(session.boot(plan: try fixturePlan("FIRST_SHOW"), size: window.bounds.size).error)

        let picture = try XCTUnwrap(session.presenter.views.values.first { $0.props["testId"] == "picture" })
        XCTAssertNil(picture.imageContentLayer?.contents, "the boot returns while the decode is still held")
        held.release()
        waitFor("the picture lands once its decode ends") { picture.imageContentLayer?.contents != nil }
    }

    /// A picture outside the window before the first tree decodes at its worker's own
    /// QoS: the first tree's wait counts only decodes for pictures on screen.
    func testTheFirstShowDoesNotCountADecodeOutsideTheWindow() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "hosted test app required") }
        let dir = try pictureFolder("first-show-outside")
        ExactImages.install()
        let session = ExactApp.shared.makeSession(label: "first-show-outside")
        let window = show(session.presenter, in: scene)
        let loader = try XCTUnwrap(session.rasters as? RasterLoader)
        let held = HeldDecodes(loader)
        defer { held.release(); session.destroy(); window.isHidden = true }

        let source = try makeAppPNG(in: dir, name: "outside.png", width: 64, height: 64)
        session.applyNow(mountBatch(id: 90, source: source, size: 48, y: Double(window.bounds.height) + 200))
        XCTAssertFalse(loader.viewOrder(try XCTUnwrap(session.presenter.views[90])).onScreen, "the picture's box is outside the window")
        waitFor("the worker reaches ImageIO") { held.qos != nil }
        held.release()
        XCTAssertNotEqual(held.qos, qos_class_main(), "a decode outside the window is not one the first tree waits for")
    }

    /// A layout asks for a picture whose header is already read, as a boot batch's layout
    /// does: the backend has the view's order on screen before a worker can take the
    /// demand, so the first show counts the decode (LLP 1011 §4).
    func testALayoutGivesTheBackendThePicturesOrderBeforeItsDemand() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "hosted test app required") }
        let dir = try pictureFolder("order-before-demand")
        let picture = try makeAppPNG(in: dir, name: "picture.png", width: 64, height: 64)
        ExactImages.install()
        let session = ExactApp.shared.makeSession(label: "order-before-demand")
        let presenter = session.presenter
        let window = show(presenter, in: scene)
        let loader = try XCTUnwrap(session.rasters as? RasterLoader)
        let backend = loader.testBackend
        let inspected = DispatchSemaphore(value: 0)
        backend.testAfterInspect = { _ in inspected.signal() }
        var asked: [(onScreen: Bool, backendOnScreen: Bool)] = []
        loader.testRequest = { [unowned loader] demand in
            let source = loader.interests[UInt32(demand.view)]?.source
            asked.append((demand.priority == 0, backend.lock.withLock { source?.order.onScreen == true }))
            return (0, 8)
        }
        defer { loader.testRequest = nil; backend.testAfterInspect = nil; session.destroy(); window.isHidden = true }

        // Load the view before it has a window, as a batch does before the presenter registers it
        let view = NodeView(id: 80, kind: "image", presenter: presenter)
        view.frame = CGRect(x: 8, y: 8, width: 48, height: 48); view.loadGeneration = 1
        presenter.views[80] = view
        XCTAssertTrue(loader.load(view, source: picture, resolver: ExactApp.shared.resolver))
        let source = try XCTUnwrap(loader.interests[80]?.source)
        // Block main without a turn of its run loop, as a batch does, so no pass gives the backend the order first
        XCTAssertEqual(inspected.wait(timeout: .now() + 30), .success, "a worker reads the picture's header")
        XCTAssertFalse(backend.lock.withLock { source.order.onScreen }, "the backend has the order the view had with no window")

        presenter.viewport.addSubview(view)
        loader.resized(view)

        XCTAssertEqual(asked.first?.onScreen, true, "the layout asks for the picture on screen")
        XCTAssertEqual(asked.first?.backendOnScreen, true, "the backend's order says on screen when the demand reaches the core")
    }

    /// A layout brings on screen a picture whose demand waits in the core, as a second
    /// layout or a scroll can before the first tree: the backend has the view's order on
    /// screen before the core sees the demand's new priority (LLP 1011 §4).
    func testALayoutGivesTheBackendThePicturesOrderBeforeItReranksItsDemand() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "hosted test app required") }
        let dir = try pictureFolder("order-before-rerank")
        ExactImages.install()
        let session = ExactApp.shared.makeSession(label: "order-before-rerank")
        let presenter = session.presenter
        let window = show(presenter, in: scene)
        let loader = try XCTUnwrap(session.rasters as? RasterLoader)
        let backend = loader.testBackend
        let held = HeldDecodes(loader)
        let inspected = DispatchSemaphore(value: 0)
        backend.testAfterInspect = { _ in inspected.signal() }
        var asked: [(onScreen: Bool, backendOnScreen: Bool)] = []
        loader.testRequest = { [unowned loader] demand in
            if demand.view == 80 {
                let source = loader.interests[80]?.source
                asked.append((demand.priority == 0, backend.lock.withLock { source?.order.onScreen == true }))
            }
            return (exact_raster_request(loader.id, demand), nil)
        }
        defer { loader.testRequest = nil; backend.testAfterInspect = nil; held.release(); session.destroy(); window.isHidden = true }

        // Hold as many decodes as may run at once, so that the picture's demand waits in the core
        let blockers = (0..<RasterWorkers.shared.activeDecodeLimit).map { i in
            let blocker = NodeView(id: UInt32(100 + i), kind: "image", presenter: presenter)
            blocker.frame = CGRect(x: 8 + 52 * CGFloat(i), y: 8, width: 48, height: 48); blocker.loadGeneration = 1
            presenter.views[blocker.id] = blocker; presenter.viewport.addSubview(blocker)
            return blocker
        }
        let view = NodeView(id: 80, kind: "image", presenter: presenter)
        view.frame = CGRect(x: 8, y: window.bounds.height + 200, width: 48, height: 48); view.loadGeneration = 1
        presenter.views[80] = view
        for picture in blockers + [view] {
            let source = try makeAppPNG(in: dir, name: "\(picture.id).png", width: 64, height: 64)
            XCTAssertTrue(loader.load(picture, source: source, resolver: ExactApp.shared.resolver))
        }
        // Block main without a turn of its run loop, so that no pass asks for or re-ranks a picture
        for _ in 0...blockers.count { XCTAssertEqual(inspected.wait(timeout: .now() + 30), .success, "a worker reads each header") }
        blockers.forEach(loader.resized)
        for _ in blockers { XCTAssertEqual(held.started.wait(timeout: .now() + 30), .success, "each decode that may run is held") }
        presenter.viewport.addSubview(view)
        loader.resized(view)
        XCTAssertEqual(asked.map(\.onScreen), [false], "the picture below the window asks for its decode, which waits in the core")

        view.frame.origin.y = 8
        loader.resized(view)

        XCTAssertEqual(asked.last?.onScreen, true, "the layout re-ranks the waiting demand on screen")
        XCTAssertEqual(asked.last?.backendOnScreen, true, "the backend's order says on screen when the core sees the new priority")
    }

    /// A session's first boot fails: the first show ends with it, so a picture
    /// mounted after it decodes at its worker's own QoS.
    func testAFailedFirstBootEndsTheFirstShow() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "hosted test app required") }
        let dir = try pictureFolder("failed-first-boot")
        ExactImages.install()
        let session = ExactApp.shared.makeSession(label: "failed-first-boot")
        let window = show(session.presenter, in: scene)
        let held = HeldDecodes(try XCTUnwrap(session.rasters as? RasterLoader))
        defer { held.release(); session.destroy(); window.isHidden = true }
        XCTAssertNotNil(session.boot(plan: Data(), size: window.bounds.size).error, "an empty plan fails to boot")

        session.applyNow(mountBatch(id: 50, source: try makeAppPNG(in: dir, name: "after.png", width: 64, height: 64), size: 48))
        waitFor("the worker reaches ImageIO") { held.qos != nil }
        held.release()
        XCTAssertNotEqual(held.qos, qos_class_main(), "the decode runs at its worker's QoS once the first show has ended")
    }

    /// An SVG on screen before the first tree decodes at its worker's own QoS: one with
    /// text renders on main, so the first tree's wait does not count it.
    func testTheFirstShowDoesNotCountAnSVGsDecode() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "hosted test app required") }
        let dir = try pictureFolder("first-show-svg")
        let svg = #"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64"><rect width="64" height="64" fill="teal"/></svg>"#
        try Data(svg.utf8).write(to: dir.appendingPathComponent("picture.svg"))
        AppFiles.learn(["roots": ["tmp": dir.path]])
        ExactSvg.install()
        ExactImages.install()
        let session = ExactApp.shared.makeSession(label: "first-show-svg")
        let window = show(session.presenter, in: scene)
        let held = HeldDecodes(try XCTUnwrap(session.rasters as? RasterLoader))
        defer { held.release(); session.destroy(); window.isHidden = true }

        session.applyNow(mountBatch(id: 70, source: "app:/tmp/picture.svg", size: 48))
        waitFor("the worker reaches the SVG's renderer") { held.qos != nil }
        held.release()
        XCTAssertNotEqual(held.qos, qos_class_main(), "an SVG's decode is not one the first tree waits for")
    }

    /// A selected generation's first tree, a launch from a delivered update, ends the
    /// first show as a boot does: a picture mounted after it decodes at its worker's own QoS.
    func testASelectedGenerationsFirstTreeEndsTheFirstShow() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "hosted test app required") }
        let app = ExactApp.shared
        let dir = try pictureFolder("selected-first-tree")
        let plan = try fixturePlan("FIRST_SHOW") // its picture is not among the app's assets, so the boot decodes nothing
        let previous = app.lastPlan.map { ExactGeneration(plan: $0, assets: app.resolver, token: app.selectedToken, module: app.lastModule) }
        app.installInitial(ExactGeneration(plan: plan, assets: app.resolver))
        ExactImages.install()
        let session = app.makeSession(label: "selected-first-tree")
        let window = show(session.presenter, in: scene)
        let held = HeldDecodes(try XCTUnwrap(session.rasters as? RasterLoader))
        defer {
            held.release(); session.destroy(); window.isHidden = true
            if let previous { app.installInitial(previous) } else {
                app.installInitial(ExactGeneration(plan: plan, assets: app.resolver, token: 2306))
                XCTAssertTrue(app.fallBackFromInitial(reason: "the selected generation test finished"))
            }
        }
        XCTAssertNil(session.boot(size: window.bounds.size).error)
        XCTAssertTrue(session.booted, "the selected generation's tree is in")

        session.applyNow(mountBatch(id: 60, source: try makeAppPNG(in: dir, name: "after.png", width: 64, height: 64), size: 48))
        waitFor("the worker reaches ImageIO") { held.qos != nil }
        held.release()
        XCTAssertNotEqual(held.qos, qos_class_main(), "the decode runs at its worker's QoS once the first show has ended")
    }
}
#endif
