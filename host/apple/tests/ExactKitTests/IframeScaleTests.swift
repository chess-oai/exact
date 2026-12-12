#if os(macOS)
import AppKit
import Metal
import WebKit
import XCTest
@testable import ExactKit
@testable import ExactWebViews

/// A scaled iframe hears its events where it is drawn: the web view converts
/// a window point by AppKit's geometry, which a layer's transform does not
/// change, so the scale is the geometry's (`FrameScaleMac.swift`).
final class IframeScaleTests: XCTestCase {
    private var session: ExactSession?
    private var window: NSWindow?

    override func tearDown() {
        session?.destroy()
        session = nil
        window?.close()
        window = nil
        super.tearDown()
    }

    private func until(_ seconds: Double, _ done: () -> Bool) {
        let deadline = Date().addingTimeInterval(seconds)
        while !done(), Date() < deadline { RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.02)) }
    }

    private func frame(scale: CGFloat, origin: [Any]? = nil) throws -> NodeView {
        guard let arm = ProcessInfo.processInfo.environment["EXACT_TEST_WEB_MODULE"] else {
            throw missing("module", "no WebKit arm: name a built one with EXACT_TEST_WEB_MODULE")
        }
        let session = ExactApp.shared.makeSession(label: "frame-scale")
        self.session = session
        session.webHost.moduleLocation = { arm }
        XCTAssertNil(session.boot(size: CGSize(width: 400, height: 300)).error)
        _ = NSApplication.shared
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 400, height: 300), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = ExactView(session: session)
        window.orderFrontRegardless()
        self.window = window
        waitForActivation(session)
        let style: [String: Any] = origin.map { ["transform_origin": $0] } ?? [:]
        session.presenter.apply(wireBatch([
            ["op": "create", "id": 7101, "kind": "iframe", "props": [:], "style": style],
            ["op": "roots", "ids": [7101]],
            ["op": "frame", "id": 7101, "x": 40.0, "y": 20.0, "w": 200.0, "h": 100.0],
        ]))
        let node = try XCTUnwrap(session.presenter.views[7101])
        until(5) { node.web != nil }
        XCTAssertNotNil(node.web, "the frame's web view is made")
        node.scale = CGPoint(x: scale, y: scale)
        node.applyTransform()
        return node
    }

    /// Where a point of the box as it is drawn (in the node's coordinates, where
    /// its layer draws no scale) lands on the page.
    private func pageLocal(_ node: NodeView, at drawn: NSPoint) throws -> NSPoint {
        try XCTUnwrap(node.web).convert(node.convert(drawn, to: nil), from: nil)
    }

    /// Scaled by half about its centre (CSS's default origin), the 200 × 100
    /// box is drawn as 100 × 50 from (50, 25); the page keeps the box's size,
    /// and a point a quarter in from the drawn corner is a quarter in on the page.
    func testAScaledFramesPageHearsPointsWhereItIsDrawn() throws {
        let node = try frame(scale: 0.5)
        let web = try XCTUnwrap(node.web)
        XCTAssertEqual(web.frame.size, CGSize(width: 200, height: 100), "the page lays out at the box")
        let local = try pageLocal(node, at: NSPoint(x: 75, y: 37.5))
        XCTAssertEqual(local.x, 50, accuracy: 0.01)
        XCTAssertEqual(local.y, 25, accuracy: 0.01)
        let drawn = web.convert(web.bounds, to: node)
        XCTAssertEqual(drawn.width, 100, accuracy: 0.01, "drawn at half the box")
        XCTAssertEqual(drawn.minX, 50, accuracy: 0.01)
        XCTAssertTrue(CATransform3DIsIdentity(node.layer?.transform ?? CATransform3DIdentity), "the layer does not scale it again")
        let hit = window?.contentView?.hitTest(window!.contentView!.convert(node.convert(NSPoint(x: 75, y: 37.5), to: nil), from: nil))
        XCTAssertTrue(hit.map { $0 === web || $0.isDescendant(of: web) } ?? false, "the drawn page takes the hit")
    }

    /// From its top left, as the Browser's floating player scales a page into
    /// its card; and back at scale 1 the page fills the box again.
    func testAFrameScaledFromItsCornerAndBack() throws {
        let node = try frame(scale: 0.25, origin: [0, 0])
        var local = try pageLocal(node, at: NSPoint(x: 10, y: 5))
        XCTAssertEqual(local.x, 40, accuracy: 0.01)
        XCTAssertEqual(local.y, 20, accuracy: 0.01)
        node.scale = CGPoint(x: 1, y: 1)
        node.applyTransform()
        local = try pageLocal(node, at: NSPoint(x: 10, y: 5))
        XCTAssertEqual(local.x, 10, accuracy: 0.01)
        XCTAssertEqual(local.y, 5, accuracy: 0.01)
        XCTAssertEqual(try XCTUnwrap(node.web).frame.size, CGSize(width: 200, height: 100))
    }

    /// A rounded frame that clips its page and has an outward focus ring clips in a box of its
    /// own while unscaled, and hands that rounded clip to its `FrameScaleHolder` once scaled,
    /// keeping the node's own layer unclipped so the focus ring shows outside the rounded corners.
    func testAClippedFrameWithAFocusRingKeepsItsPageInsideTheClip() throws {
        let node = try frame(scale: 1)
        node.applyStyle(node.presented([
            "overflow_x": "hidden", "overflow_y": "hidden", "border_radius": 20,
            "looks": ["focus_visible": ["outline_style": "solid", "outline_width": 2, "outline_color": [255, 0, 0, 255]]],
        ]))
        let box = try XCTUnwrap(node.clipBox, "the ring leaves the clip to a box")
        XCTAssertFalse(node.clipsToBounds)
        XCTAssertTrue(box.clipsToBounds)
        let web = try XCTUnwrap(node.web)
        XCTAssertTrue(web.isDescendant(of: box), "the page is clipped")
        node.scale = CGPoint(x: 0.5, y: 0.5)
        node.applyTransform()
        let holder = try XCTUnwrap(node.frameHolder)
        XCTAssertTrue(web.isDescendant(of: holder))
        XCTAssertEqual(holder.layer?.masksToBounds, true, "the holder clips the scaled page")
        XCTAssertEqual(holder.layer?.cornerRadius ?? 0, 20, accuracy: 0.01, "keeping its rounded corners")
        XCTAssertNil(node.clipBox, "the holder owns the clip so transforms are never cropped by node bounds")
        XCTAssertFalse(node.clipsToBounds, "the node stays unclipped for its focus ring")
    }

    /// A list that turns the box under an unequal `scale` keeps the web view's
    /// `transform-origin` where it is: view geometry drops the shear the two
    /// make, and only from the linear part.
    func testATurningListUnderAnUnequalScaleKeepsItsOrigin() throws {
        let node = try frame(scale: 1)
        let web = try XCTUnwrap(node.web)
        let half = sqrt(0.5)
        session?.presenter.apply(wireBatch([
            ["op": "frame", "id": 7101, "x": 40.0, "y": 20.0, "w": 100.0, "h": 100.0],
            ["op": "present", "id": 7101, "property": "scale", "x": 2.0, "y": 1.0],
            ["op": "style", "id": 7101, "style": ["transform": [half, half, -half, half, 0, 0]]],
        ]))
        XCTAssertTrue(CATransform3DIsIdentity(node.layer?.transform ?? CATransform3DIdentity), "the holder takes it")
        let origin = web.convert(NSPoint(x: 50, y: 50), to: node)
        XCTAssertEqual(origin.x, 50, accuracy: 0.01)
        XCTAssertEqual(origin.y, 50, accuracy: 0.01)
    }

    /// A frame that clips its overflow moves its clip with the page a list
    /// moves: the holder clips it, with the box's corners, and takes the hits
    /// where it is drawn, past the box.
    func testAClippingFramesHolderClipsThePageItMoves() throws {
        let node = try frame(scale: 1, origin: [0, 0])
        let web = try XCTUnwrap(node.web)
        // `translateX(200px) skewX(45deg)`, whose shear the holder leaves out.
        session?.presenter.apply(wireBatch([
            ["op": "style", "id": 7101, "style": ["overflow_x": "hidden", "overflow_y": "hidden", "border_radius": 12,
                                                  "transform_origin": [0.0, 0.0], "transform": [1, 0, 1, 1, 200, 0]]],
        ]))
        let holder = try XCTUnwrap(web.superview as? FrameScaleHolder)
        XCTAssertFalse(node.clipsToBounds, "the node leaves the page to its holder")
        XCTAssertEqual(node.layer?.cornerRadius ?? -1, 0)
        XCTAssertEqual(holder.layer?.masksToBounds, true)
        XCTAssertEqual(holder.layer?.cornerRadius ?? 0, 12)
        XCTAssertEqual(web.convert(web.bounds, to: node).minX, 200, accuracy: 0.01)
        let point = node.convert(NSPoint(x: 250, y: 50), to: nil)
        let hit = window?.contentView?.hitTest(window!.contentView!.convert(point, from: nil))
        XCTAssertTrue(hit.map { $0 === web || $0.isDescendant(of: web) } ?? false, "the moved page takes the hit")
    }

    /// A `transform` list's retained scale and translation go through `FrameScaleHolder`
    /// in CSS order after `scale`, so guest clicks land where drawn; a turning list
    /// falls back to the layer with `scale` in CSS order; attaching `web` after
    /// `applyStyle` updates the layer from sheared to upright immediately.
    func testTransformListPlacesWebViewThroughHolderAndDeliversGuestClicks() throws {
        let node = try frame(scale: 1, origin: [0, 0])
        let web = try XCTUnwrap(node.web as? WKWebView)
        let win = try XCTUnwrap(window)
        let shear = tan(20 * Double.pi / 180)
        // Resize to 100×50 at (40, 20) and apply `skewX(20deg) scale(2)` about `0 0`.
        session?.presenter.apply(wireBatch([
            ["op": "frame", "id": 7101, "x": 40.0, "y": 20.0, "w": 100.0, "h": 50.0],
            ["op": "style", "id": 7101, "style": ["transform_origin": [0.0, 0.0], "transform": [2, 0, 2 * shear, 2, 0, 0]]],
        ]))
        XCTAssertTrue(CATransform3DIsIdentity(node.layer?.transform ?? CATransform3DIdentity), "retained scale stays off layer")
        // Guest page with buttons at (25, 25) (draws at (50, 50)) and (75, 40) (draws at (150, 80), past node.bounds).
        let name = "app:/tmp/frame-scale-\(UUID().uuidString).html"
        let file = try XCTUnwrap(AppFiles.url(name))
        try FileManager.default.createDirectory(at: file.deletingLastPathComponent(), withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: file) }
        try Data("""
        <!doctype html><body style="margin:0">
        <button id="a" style="position:fixed;left:15px;top:15px;width:20px;height:20px"
          onclick="parent.postMessage('a:' + event.clientX + ',' + event.clientY, '*')"></button>
        <button id="b" style="position:fixed;left:65px;top:30px;width:20px;height:20px"
          onclick="parent.postMessage('b:' + event.clientX + ',' + event.clientY, '*')"></button>
        </body>
        """.utf8).write(to: file)
        let loaded = expectation(description: "guest loaded")
        var messages: [String] = []
        session?.presenter.onLoad = { if $0 == 7101 { loaded.fulfill() } }
        session?.presenter.onMessage = { id, value in if id == 7101 { messages.append(value) } }
        node.handlers.formUnion(["load", "message"])
        session?.presenter.apply(wireBatch([
            ["op": "props", "id": 7101, "set": ["src": name], "clear": []],
        ]))
        wait(for: [loaded], timeout: 15)
        for (drawn, want): (NSPoint, NSPoint) in [(NSPoint(x: 50, y: 50), NSPoint(x: 25, y: 25)), (NSPoint(x: 150, y: 80), NSPoint(x: 75, y: 40))] {
            let local = try pageLocal(node, at: drawn)
            XCTAssertEqual(local.x, want.x, accuracy: 0.01, "\(drawn)")
            XCTAssertEqual(local.y, want.y, accuracy: 0.01, "\(drawn)")
            let winPoint = node.convert(drawn, to: nil)
            let hit = win.contentView?.hitTest(win.contentView!.convert(winPoint, from: nil))
            XCTAssertTrue(hit.map { $0 === web || $0.isDescendant(of: web) } ?? false, "hit at \(drawn) reaches web")
        }
        // Deliver real clicks at drawn (50, 50) -> guest (25, 25) and drawn (150, 80) -> guest (75, 40).
        for (index, (drawn, prefix)) in [(NSPoint(x: 50, y: 50), "a:"), (NSPoint(x: 150, y: 80), "b:")].enumerated() {
            let clickWin = node.convert(drawn, to: nil)
            let down = try XCTUnwrap(NSEvent.mouseEvent(with: .leftMouseDown, location: clickWin, modifierFlags: [], timestamp: Double(index) * 0.1,
                windowNumber: win.windowNumber, context: nil, eventNumber: index * 2 + 1, clickCount: 1, pressure: 1))
            let up = try XCTUnwrap(NSEvent.mouseEvent(with: .leftMouseUp, location: clickWin, modifierFlags: [], timestamp: Double(index) * 0.1 + 0.01,
                windowNumber: win.windowNumber, context: nil, eventNumber: index * 2 + 2, clickCount: 1, pressure: 0))
            let hitView = try XCTUnwrap(win.contentView?.hitTest(win.contentView!.convert(clickWin, from: nil)))
            hitView.mouseDown(with: down)
            hitView.mouseUp(with: up)
            until(3) { messages.contains { $0.hasPrefix(prefix) } }
            XCTAssertTrue(messages.contains { $0.hasPrefix(prefix) }, "guest button \(prefix) clicked via drawn \(drawn); got \(messages)")
        }

        // scale="2 1" + transform="translate(20px, 0px) skewX(20deg)" about 0 0 -> x = 40..240 (scale · translate).
        session?.presenter.apply(wireBatch([
            ["op": "present", "id": 7101, "property": "scale", "x": 2.0, "y": 1.0],
            ["op": "style", "id": 7101, "style": ["transform_origin": [0.0, 0.0], "transform": [1, 0, shear, 1, 20, 0]]],
        ]))
        XCTAssertTrue(CATransform3DIsIdentity(node.layer?.transform ?? CATransform3DIdentity))
        let translatedDrawn = web.convert(web.bounds, to: node)
        XCTAssertEqual(translatedDrawn.minX, 40, accuracy: 0.01)
        XCTAssertEqual(translatedDrawn.maxX, 240, accuracy: 0.01)

        // `rotate(90deg) skewX(20deg)` about 0 0 -> retained rotation goes through holder geometry
        // so guest button (25, 25) draws at (-25, 25) and receives real clicks there.
        session?.presenter.apply(wireBatch([
            ["op": "present", "id": 7101, "property": "scale", "x": 1.0, "y": 1.0],
            ["op": "style", "id": 7101, "style": ["transform_origin": [0.0, 0.0], "transform": [0, 1, -1, shear, 0, 0]]],
        ]))
        XCTAssertTrue(CATransform3DIsIdentity(node.layer?.transform ?? CATransform3DIdentity), "retained rotation stays off layer")
        let rotLocal = try pageLocal(node, at: NSPoint(x: -25, y: 25))
        XCTAssertEqual(rotLocal.x, 25, accuracy: 0.05)
        XCTAssertEqual(rotLocal.y, 25, accuracy: 0.05)
        let rotWin = node.convert(NSPoint(x: -25, y: 25), to: nil)
        let rotHit = try XCTUnwrap(win.contentView?.hitTest(win.contentView!.convert(rotWin, from: nil)))
        XCTAssertTrue(rotHit === web || rotHit.isDescendant(of: web), "rotated hit at (-25, 25) reaches web")
        messages.removeAll()
        let rotDown = try XCTUnwrap(NSEvent.mouseEvent(with: .leftMouseDown, location: rotWin, modifierFlags: [], timestamp: 0.5,
            windowNumber: win.windowNumber, context: nil, eventNumber: 11, clickCount: 1, pressure: 1))
        let rotUp = try XCTUnwrap(NSEvent.mouseEvent(with: .leftMouseUp, location: rotWin, modifierFlags: [], timestamp: 0.51,
            windowNumber: win.windowNumber, context: nil, eventNumber: 12, clickCount: 1, pressure: 0))
        rotHit.mouseDown(with: rotDown)
        rotHit.mouseUp(with: rotUp)
        until(3) { messages.contains { $0.hasPrefix("a:") } }
        XCTAssertTrue(messages.contains { $0.hasPrefix("a:") }, "rotated guest button clicked at (-25, 25); got \(messages)")

        // scale="2 1" + transform="rotate(90deg) skewX(20deg)" about 0 0 -> holder carries scale(2,1) · rotate(90deg) (100×100).
        session?.presenter.apply(wireBatch([
            ["op": "present", "id": 7101, "property": "scale", "x": 2.0, "y": 1.0],
        ]))
        XCTAssertTrue(CATransform3DIsIdentity(node.layer?.transform ?? CATransform3DIdentity))
        let rotated = web.convert(web.bounds, to: node)
        XCTAssertEqual(rotated.width, 100, accuracy: 0.05)
        XCTAssertEqual(rotated.height, 100, accuracy: 0.05)
        let scaledRotLocal = try pageLocal(node, at: NSPoint(x: -50, y: 25))
        XCTAssertEqual(scaledRotLocal.x, 25, accuracy: 0.05)
        XCTAssertEqual(scaledRotLocal.y, 25, accuracy: 0.05)
        // Clearing transform resets holder rotation back to 0.
        session?.presenter.apply(wireBatch([
            ["op": "present", "id": 7101, "property": "scale", "x": 1.0, "y": 1.0],
            ["op": "style", "id": 7101, "style": ["transform_origin": [0.0, 0.0]]],
        ]))
        XCTAssertEqual((web.superview as? FrameScaleHolder)?.frameRotation ?? 0, 0, accuracy: 0.01)
        XCTAssertEqual(web.convert(web.bounds, to: node), node.bounds)

        // Attaching `web` after `applyStyle` switches layer from sheared to upright/identity immediately.
        let p = Presenter()
        p.apply(wireBatch([
            ["op": "create", "id": 7102, "kind": "iframe", "style": ["transform_origin": [0.0, 0.0], "transform": [1.0, 0.0, shear, 1.0, 0.0, 0.0]]],
            ["op": "roots", "ids": [7102]],
            ["op": "frame", "id": 7102, "x": 0.0, "y": 0.0, "w": 100.0, "h": 50.0],
        ]))
        let late = try XCTUnwrap(p.views[7102])
        XCTAssertEqual(late.layer?.affineTransform().c ?? 0, shear, accuracy: 1e-6, "sheared before web attaches")
        let attached = NSView(frame: late.bounds)
        late.addSubview(attached)
        late.web = attached
        XCTAssertTrue(CATransform3DIsIdentity(late.layer?.transform ?? CATransform3DIdentity), "upright once web attaches")
    }

    /// A transformed iframe with `clip-path` applies the clip in holder
    /// coordinates and hit-tests against the same path, both when `clip-path`
    /// arrives with the transform and when it was already on the node before
    /// the holder was created.
    func testAClippedFramesHolderAppliesClipPathInHolderCoordinatesAndHitTests() throws {
        let node = try frame(scale: 1, origin: [0, 0])
        let web = try XCTUnwrap(node.web)
        let win = try XCTUnwrap(window)
        let inset0: [String: Any] = ["shape": "inset", "values": Array(repeating: 0.0, count: 24)]
        let inset20: [String: Any] = ["shape": "inset", "values": [
            20.0, 0.0, 20.0, 0.0, 20.0, 0.0, 20.0, 0.0,
            0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0,
        ]]
        func hitAt(_ local: NSPoint) -> NSView? {
            let winPoint = node.convert(local, to: nil)
            return win.contentView?.hitTest(win.contentView!.convert(winPoint, from: nil))
        }
        // Apply clip-path before any transform creates a holder, then add `translateX(200px) skewX(45deg)`.
        session?.presenter.apply(wireBatch([
            ["op": "frame", "id": 7101, "x": 40.0, "y": 20.0, "w": 100.0, "h": 100.0],
            ["op": "style", "id": 7101, "style": ["clip_path": inset0]],
        ]))
        XCTAssertTrue(node.layer?.mask is CAShapeLayer, "node holds clip-path before holder exists")
        session?.presenter.apply(wireBatch([
            ["op": "style", "id": 7101, "style": [
                "clip_path": inset0,
                "transform_origin": [0.0, 0.0],
                "transform": [1.0, 0.0, 1.0, 1.0, 200.0, 0.0],
            ]],
        ]))
        let holder = try XCTUnwrap(web.superview as? FrameScaleHolder)
        XCTAssertNil(node.layer?.mask, "node layer must not clip the moved holder")
        let mask = try XCTUnwrap(holder.layer?.mask as? CAShapeLayer, "holder carries clip-path mask")
        let path = try XCTUnwrap(mask.path)
        XCTAssertTrue(path.contains(CGPoint(x: 50, y: 50)), "clip path is in holder coordinates")
        let hitMoved = hitAt(NSPoint(x: 250, y: 50))
        XCTAssertTrue(hitMoved.map { $0 === web || $0.isDescendant(of: web) } ?? false, "hit at (250, 50) reaches web")
        let hitOld = hitAt(NSPoint(x: 50, y: 50))
        XCTAssertFalse(hitOld.map { $0 === web || $0.isDescendant(of: web) } ?? false, "untransformed (50, 50) misses web")

        // Narrower clip-path (`inset(20px)`): inside the inset hits web, outside misses.
        session?.presenter.apply(wireBatch([
            ["op": "style", "id": 7101, "style": [
                "clip_path": inset20,
                "transform_origin": [0.0, 0.0],
                "transform": [1.0, 0.0, 1.0, 1.0, 200.0, 0.0],
            ]],
        ]))
        let hitInsideInset = hitAt(NSPoint(x: 250, y: 50))
        XCTAssertTrue(hitInsideInset.map { $0 === web || $0.isDescendant(of: web) } ?? false, "(250, 50) inside inset(20px)")
        let hitOutsideInset = hitAt(NSPoint(x: 205, y: 50))
        XCTAssertFalse(hitOutsideInset.map { $0 === web || $0.isDescendant(of: web) || $0 === node } ?? false, "(205, 50) outside inset(20px)")

        // Clearing the transform keeps the clip-path active at identity.
        session?.presenter.apply(wireBatch([
            ["op": "style", "id": 7101, "style": ["clip_path": inset20]],
        ]))
        XCTAssertNil(node.layer?.mask)
        XCTAssertTrue(holder.layer?.mask is CAShapeLayer)
        let hitIdentityIn = hitAt(NSPoint(x: 50, y: 50))
        XCTAssertTrue(hitIdentityIn.map { $0 === web || $0.isDescendant(of: web) } ?? false)
        let hitIdentityOut = hitAt(NSPoint(x: 5, y: 50))
        XCTAssertFalse(hitIdentityOut.map { $0 === web || $0.isDescendant(of: web) || $0 === node } ?? false)
    }

    /// A clipping iframe with non-uniform corner radii installs the resolved
    /// corner path mask on its holder and keeps it when the transform clears.
    func testAClippingFramesHolderKeepsNonUniformCornerRadiiMask() throws {
        let node = try frame(scale: 1, origin: [0, 0])
        let web = try XCTUnwrap(node.web)
        let alternating: [String: Any] = [
            "overflow_x": "hidden",
            "overflow_y": "hidden",
            "border_radius_top_left": 30.0,
            "border_radius_top_right": 10.0,
            "border_radius_bottom_right": 30.0,
            "border_radius_bottom_left": 10.0,
        ]
        session?.presenter.apply(wireBatch([
            ["op": "frame", "id": 7101, "x": 40.0, "y": 20.0, "w": 100.0, "h": 100.0],
            ["op": "style", "id": 7101, "style": alternating],
        ]))
        XCTAssertTrue(node.layer?.mask is CAShapeLayer, "node masks non-uniform corners before holder exists")

        var transformed = alternating
        transformed["transform_origin"] = [0.0, 0.0]
        transformed["transform"] = [1.0, 0.0, 1.0, 1.0, 200.0, 0.0]
        session?.presenter.apply(wireBatch([
            ["op": "style", "id": 7101, "style": transformed],
        ]))
        let holder = try XCTUnwrap(web.superview as? FrameScaleHolder)
        func assertAlternatingCornerMask(on layer: CALayer?, _ label: String) throws {
            XCTAssertEqual(layer?.masksToBounds, true, label)
            XCTAssertEqual(layer?.cornerRadius ?? -1, 0, label)
            let shape = try XCTUnwrap(layer?.mask as? CAShapeLayer, "\(label): expected corner shape mask")
            let path = try XCTUnwrap(shape.path, "\(label): expected mask path")
            XCTAssertTrue(path.contains(CGPoint(x: 50, y: 50)), "\(label): centre inside")
            // Top-left has 30 px radius: (5, 5) lies outside the arc (dist ~35.4 > 30).
            XCTAssertFalse(path.contains(CGPoint(x: 5, y: 5)), "\(label): 30 px top-left excludes (5, 5)")
            // Top-right has 10 px radius: (95, 5) lies inside the arc (dist ~7.1 < 10), (99, 1) outside.
            XCTAssertTrue(path.contains(CGPoint(x: 95, y: 5)), "\(label): 10 px top-right includes (95, 5)")
            XCTAssertFalse(path.contains(CGPoint(x: 99, y: 1)), "\(label): 10 px top-right excludes (99, 1)")
        }
        XCTAssertNil(node.layer?.mask, "node layer must not mask out moved holder")
        XCTAssertEqual(node.layer?.cornerRadius ?? -1, 0)
        try assertAlternatingCornerMask(on: holder.layer, "transformed")

        // Clearing the transform leaves the holder at identity with the alternating corner mask intact.
        session?.presenter.apply(wireBatch([
            ["op": "style", "id": 7101, "style": alternating],
        ]))
        XCTAssertNil(node.layer?.mask)
        try assertAlternatingCornerMask(on: holder.layer, "cleared")

        // Switching to a single circular corner radius drops the shape mask for `cornerRadius`.
        session?.presenter.apply(wireBatch([
            ["op": "style", "id": 7101, "style": ["overflow_x": "hidden", "overflow_y": "hidden", "border_radius": 12.0]],
        ]))
        XCTAssertNil(holder.layer?.mask)
        XCTAssertEqual(holder.layer?.cornerRadius ?? -1, 12)
        XCTAssertEqual(holder.layer?.masksToBounds, true)
    }

    /// A macOS iframe whose holder moved it past its old frame rejects hits
    /// outside the holder so clicks at its old location reach a sibling behind it.
    func testATransformedFramesOldLocationPassesHitsToASiblingBehindIt() throws {
        guard let arm = ProcessInfo.processInfo.environment["EXACT_TEST_WEB_MODULE"] else {
            throw missing("module", "no WebKit arm: name a built one with EXACT_TEST_WEB_MODULE")
        }
        let session = ExactApp.shared.makeSession(label: "frame-hit-pass")
        self.session = session
        session.webHost.moduleLocation = { arm }
        XCTAssertNil(session.boot(size: CGSize(width: 400, height: 300)).error)
        _ = NSApplication.shared
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 400, height: 300), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = ExactView(session: session)
        window.orderFrontRegardless()
        self.window = window
        waitForActivation(session)
        session.presenter.apply(wireBatch([
            ["op": "create", "id": 7200, "kind": "view", "style": [:]],
            ["op": "create", "id": 7201, "kind": "view", "props": ["testId": "under"], "handlers": ["press"], "style": [:]],
            ["op": "create", "id": 7202, "kind": "iframe", "props": [:], "style": [
                "transform_origin": [0.0, 0.0],
                "transform": [1.0, 0.0, 1.0, 1.0, 200.0, 0.0],
            ]],
            ["op": "children", "id": 7200, "ids": [7201, 7202]],
            ["op": "roots", "ids": [7200]],
            ["op": "frame", "id": 7200, "x": 0.0, "y": 0.0, "w": 400.0, "h": 300.0],
            ["op": "frame", "id": 7201, "x": 0.0, "y": 0.0, "w": 100.0, "h": 100.0],
            ["op": "frame", "id": 7202, "x": 0.0, "y": 0.0, "w": 100.0, "h": 100.0],
        ]))
        let root = try XCTUnwrap(session.presenter.views[7200])
        let under = try XCTUnwrap(session.presenter.views[7201])
        let iframe = try XCTUnwrap(session.presenter.views[7202])
        until(5) { iframe.web != nil }
        let web = try XCTUnwrap(iframe.web)
        func hitAt(_ rootPoint: NSPoint) -> NSView? {
            let winPoint = root.convert(rootPoint, to: nil)
            return window.contentView?.hitTest(window.contentView!.convert(winPoint, from: nil))
        }
        let hitGuest = hitAt(NSPoint(x: 250, y: 50))
        XCTAssertTrue(hitGuest.map { $0 === web || $0.isDescendant(of: web) } ?? false, "(250, 50) hits the moved guest")
        let hitUnder = hitAt(NSPoint(x: 50, y: 50))
        XCTAssertTrue(hitUnder === under, "(50, 50) must pass through iframe to sibling button behind it; got \(String(describing: hitUnder))")

        // Clearing the transform moves the holder back to (0, 0, 100, 100) so (50, 50) hits the guest again.
        session.presenter.apply(wireBatch([
            ["op": "style", "id": 7202, "style": [:]],
        ]))
        let hitRestored = hitAt(NSPoint(x: 50, y: 50))
        XCTAssertTrue(hitRestored.map { $0 === web || $0.isDescendant(of: web) } ?? false, "cleared transform hits guest at (50, 50)")
    }

    /// A red iframe with `clip-path="inset(20px)"` masks its own background and
    /// border alongside its guest both while transformed and after the
    /// transform clears, without clipping the moved holder against the old frame.
    func testAClippedFramesOwnPaintKeepsItsMaskWithAndAfterTransform() throws {
        guard let arm = ProcessInfo.processInfo.environment["EXACT_TEST_WEB_MODULE"] else {
            throw missing("module", "no WebKit arm: name a built one with EXACT_TEST_WEB_MODULE")
        }
        let session = ExactApp.shared.makeSession(label: "frame-own-mask")
        self.session = session
        session.webHost.moduleLocation = { arm }
        XCTAssertNil(session.boot(size: CGSize(width: 400, height: 200)).error)
        _ = NSApplication.shared
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 400, height: 200), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = ExactView(session: session)
        window.orderFrontRegardless()
        self.window = window
        waitForActivation(session)
        let inset20: [String: Any] = ["shape": "inset", "values": [
            20.0, 0.0, 20.0, 0.0, 20.0, 0.0, 20.0, 0.0,
            0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0,
        ]]
        let redStyle: [String: Any] = [
            "background_color": [255.0, 0.0, 0.0, 255.0],
            "border_width": 24.0,
            "border_color_top": [0.0, 0.0, 255.0, 255.0],
            "clip_path": inset20,
        ]
        session.presenter.apply(wireBatch([
            ["op": "create", "id": 7300, "kind": "view", "style": ["background_color": [255.0, 255.0, 255.0, 255.0]]],
            ["op": "create", "id": 7301, "kind": "iframe", "props": [:], "style": redStyle],
            ["op": "children", "id": 7300, "ids": [7301]],
            ["op": "roots", "ids": [7300]],
            ["op": "frame", "id": 7300, "x": 0.0, "y": 0.0, "w": 400.0, "h": 200.0],
            ["op": "frame", "id": 7301, "x": 0.0, "y": 0.0, "w": 100.0, "h": 100.0],
        ]))
        let root = try XCTUnwrap(session.presenter.views[7300])
        let iframe = try XCTUnwrap(session.presenter.views[7301])
        until(5) { iframe.web != nil }
        let web = try XCTUnwrap(iframe.web)
        // Hide the live remote web view while inspecting the iframe's own paint through Capture.
        web.isHidden = true
        defer { web.isHidden = false }

        func assertColor(_ rep: NSBitmapImageRep, x: Int, y: Int, r: CGFloat, g: CGFloat, b: CGFloat, _ msg: String) throws {
            let c = try XCTUnwrap(rep.colorAt(x: x, y: y), msg)
            XCTAssertEqual(c.redComponent, r, accuracy: 0.05, "\(msg): r=\(c.redComponent) g=\(c.greenComponent) b=\(c.blueComponent)")
            XCTAssertEqual(c.greenComponent, g, accuracy: 0.05, "\(msg): r=\(c.redComponent) g=\(c.greenComponent) b=\(c.blueComponent)")
            XCTAssertEqual(c.blueComponent, b, accuracy: 0.05, "\(msg): r=\(c.redComponent) g=\(c.greenComponent) b=\(c.blueComponent)")
        }

        // Before holder exists: (5, 5) is masked out (white), (22, 50) is blue border, (50, 50) is red fill.
        let before = try XCTUnwrap(Capture.picture(of: root, scale: 1))
        try assertColor(before, x: 5, y: 5, r: 1, g: 1, b: 1, "before transform: (5, 5) masked")
        try assertColor(before, x: 22, y: 50, r: 0, g: 0, b: 1, "before transform: (22, 50) blue border")
        try assertColor(before, x: 50, y: 50, r: 1, g: 0, b: 0, "before transform: (50, 50) red fill")

        // With translateX(200px) skewX(45deg): holder carries the mask and the own paint moves with it.
        var moved = redStyle
        moved["transform_origin"] = [0.0, 0.0]
        moved["transform"] = [1.0, 0.0, 1.0, 1.0, 200.0, 0.0]
        session.presenter.apply(wireBatch([
            ["op": "style", "id": 7301, "style": moved],
        ]))
        XCTAssertNotNil(iframe.frameHolder)
        XCTAssertNil(iframe.layer?.mask, "node layer must not clip the moved holder")
        let during = try XCTUnwrap(Capture.picture(of: root, scale: 1))
        try assertColor(during, x: 5, y: 5, r: 1, g: 1, b: 1, "transformed: old (5, 5) not red")
        try assertColor(during, x: 50, y: 50, r: 1, g: 1, b: 1, "transformed: old (50, 50) not red")
        try assertColor(during, x: 205, y: 5, r: 1, g: 1, b: 1, "transformed: (205, 5) masked by inset(20px)")
        try assertColor(during, x: 222, y: 50, r: 0, g: 0, b: 1, "transformed: (222, 50) blue border inside clip-path")
        try assertColor(during, x: 250, y: 50, r: 1, g: 0, b: 0, "transformed: (250, 50) red fill inside clip-path")

        // Clearing the transform leaves the holder at identity: (5, 5) stays masked out, (22, 50) is blue, (50, 50) is red.
        session.presenter.apply(wireBatch([
            ["op": "style", "id": 7301, "style": redStyle],
        ]))
        let after = try XCTUnwrap(Capture.picture(of: root, scale: 1))
        try assertColor(after, x: 5, y: 5, r: 1, g: 1, b: 1, "cleared transform: (5, 5) must stay masked")
        try assertColor(after, x: 22, y: 50, r: 0, g: 0, b: 1, "cleared transform: (22, 50) blue border")
        try assertColor(after, x: 50, y: 50, r: 1, g: 0, b: 0, "cleared transform: (50, 50) red fill")
    }

    /// A session in a window `width` wide, its presenter applying `ops`.
    private func page(_ label: String, width: CGFloat = 400, _ ops: [[String: Any]]) throws -> ExactSession {
        guard let arm = ProcessInfo.processInfo.environment["EXACT_TEST_WEB_MODULE"] else {
            throw missing("module", "no WebKit arm: name a built one with EXACT_TEST_WEB_MODULE")
        }
        let session = ExactApp.shared.makeSession(label: label)
        self.session = session
        session.webHost.moduleLocation = { arm }
        XCTAssertNil(session.boot(size: CGSize(width: width, height: 300)).error)
        _ = NSApplication.shared
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: width, height: 300), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = ExactView(session: session)
        window.orderFrontRegardless()
        self.window = window
        waitForActivation(session)
        session.presenter.apply(wireBatch(ops))
        return session
    }

    /// With a `transform` list, the holder carries the frame's own `translate`
    /// as well, so the page hears a click where the frame is drawn, and the
    /// host's geometry (`drawnRect`, `pressInside`, the agent's box) follows
    /// the holder, a turn included.
    func testAListedFramesTranslateAndGeometryFollowTheHolder() throws {
        let session = try page("frame-translate", [
            ["op": "create", "id": 7300, "kind": "view", "style": [:]],
            ["op": "create", "id": 7301, "kind": "iframe", "props": [:], "style": [
                "transform_origin": [0.0, 0.0], "transform": [1.0, 0.0, 1.0, 1.0, 100.0, 0.0],
            ]],
            ["op": "children", "id": 7300, "ids": [7301]],
            ["op": "roots", "ids": [7300]],
            ["op": "frame", "id": 7300, "x": 0.0, "y": 0.0, "w": 400.0, "h": 300.0],
            ["op": "frame", "id": 7301, "x": 0.0, "y": 0.0, "w": 100.0, "h": 100.0],
            ["op": "present", "id": 7301, "property": "translate", "x": 40.0, "y": 0.0],
        ])
        let root = try XCTUnwrap(session.presenter.views[7300])
        let iframe = try XCTUnwrap(session.presenter.views[7301])
        until(5) { iframe.web != nil }
        let web = try XCTUnwrap(iframe.web)
        let holder = try XCTUnwrap(iframe.frameHolder)
        XCTAssertEqual(holder.frame.minX, 140, accuracy: 0.01, "`translateX(100px) skewX(45deg)` drawn upright after `translate: 40px`")
        XCTAssertTrue(CATransform3DIsIdentity(iframe.layer?.transform ?? CATransform3DIdentity), "the holder carries `translate`, not the layer")
        XCTAssertEqual(web.convert(root.convert(NSPoint(x: 150, y: 50), to: nil), from: nil).x, 10, accuracy: 0.01, "x = 150 is the page's x = 10")
        let drawn = iframe.drawnRect(iframe.bounds, in: root)
        XCTAssertEqual(drawn.minX, 140, accuracy: 0.01)
        XCTAssertEqual(drawn.width, 100, accuracy: 0.01)
        XCTAssertTrue(iframe.drawnOffFrame)
        XCTAssertEqual(Agent.box(iframe.bounds, of: iframe, viewport: session.presenter.viewport).minX, 140, accuracy: 0.01)
        XCTAssertTrue(iframe.pressInside(root.convert(NSPoint(x: 190, y: 50), to: nil)), "inside the frame as drawn")
        XCTAssertFalse(iframe.pressInside(root.convert(NSPoint(x: 50, y: 50), to: nil)), "inside its laid-out box only")
        session.presenter.apply(wireBatch([["op": "present", "id": 7301, "property": "rotate", "x": 90.0]]))
        let turned = iframe.drawnRect(iframe.bounds, in: root), placed = root.convert(holder.bounds, from: holder)
        XCTAssertNotEqual(holder.frameRotation, 0, "the turn goes through the holder")
        for (got, want) in [(turned.minX, placed.minX), (turned.minY, placed.minY), (turned.maxX, placed.maxX), (turned.maxY, placed.maxY)] {
            XCTAssertEqual(got, want, accuracy: 0.01, "drawn \(turned) where AppKit places the holder \(placed)")
        }
    }

    /// A root frame whose holder carries its list makes the document reach the
    /// page where it is drawn, so scrolling reaches it.
    func testARootFramesDocumentReachesWhereItsHolderDrawsIt() throws {
        let session = try page("frame-root-document", [
            ["op": "create", "id": 7310, "kind": "iframe", "props": [:], "style": [
                "transform_origin": [0.0, 0.0], "transform": [1.0, 0.0, 1.0, 1.0, 500.0, 0.0],
            ]],
            ["op": "roots", "ids": [7310]],
            ["op": "frame", "id": 7310, "x": 0.0, "y": 0.0, "w": 100.0, "h": 100.0],
            ["op": "content", "id": 7310, "w": 100.0, "h": 100.0],
        ])
        let iframe = try XCTUnwrap(session.presenter.views[7310])
        until(5) { iframe.web != nil }
        let web = try XCTUnwrap(iframe.web)
        XCTAssertNotNil(iframe.frameHolder)
        XCTAssertEqual(session.presenter.root.frame.width, 600, accuracy: 0.01, "`translateX(500px)` drawn upright without manual fitDocument")
        // Async attachment (`WebModule.replaceView`) after a batch must re-fit the document from 700 (sheared) to 600 (upright holder).
        web.removeFromSuperview()
        iframe.web = nil
        XCTAssertEqual(session.presenter.root.frame.width, 700, accuracy: 0.01, "without web, layer shear reaches 700")
        iframe.addSubview(web)
        iframe.web = web
        XCTAssertEqual(session.presenter.root.frame.width, 600, accuracy: 0.01, "attaching web refits document to upright holder")
        // Also when the root iframe clips (`overflow: hidden`), document reaches where the holder draws it.
        session.presenter.apply(wireBatch([
            ["op": "style", "id": 7310, "style": [
                "overflow_x": "hidden", "overflow_y": "hidden",
                "transform_origin": [0.0, 0.0], "transform": [1.0, 0.0, 1.0, 1.0, 500.0, 0.0],
            ]],
        ]))
        XCTAssertEqual(session.presenter.root.frame.width, 600, accuracy: 0.01, "clipping root iframe reaches its holder")
    }

    /// The outer shadow, on the node's layer outside the holder's clip, and the
    /// inset shadow, in the holder, move with the frame, and come back with it.
    func testAFramesShadowsFollowItsHolder() throws {
        let session = try page("frame-shadow", [
            ["op": "create", "id": 7320, "kind": "iframe", "props": [:], "style": [
                "overflow_x": "hidden", "overflow_y": "hidden",
                "box_shadow": [["o": [0.0, 8.0], "c": [0.0, 0.0, 0.0, 1.0]], ["o": [0.0, 0.0], "b": 4.0, "c": [0.0, 0.0, 0.0, 1.0], "i": true]],
            ]],
            ["op": "roots", "ids": [7320]],
            ["op": "frame", "id": 7320, "x": 0.0, "y": 0.0, "w": 100.0, "h": 100.0],
        ])
        let iframe = try XCTUnwrap(session.presenter.views[7320])
        until(5) { iframe.web != nil }
        let outer = try XCTUnwrap(iframe.shadowCaster)
        let rest = outer.frame
        session.presenter.apply(wireBatch([
            ["op": "style", "id": 7320, "style": [
                "overflow_x": "hidden", "overflow_y": "hidden",
                "box_shadow": [["o": [0.0, 8.0], "c": [0.0, 0.0, 0.0, 1.0]], ["o": [0.0, 0.0], "b": 4.0, "c": [0.0, 0.0, 0.0, 1.0], "i": true]],
                "transform_origin": [0.0, 0.0], "transform": [1.0, 0.0, 1.0, 1.0, 200.0, 0.0],
            ]],
        ]))
        let holder = try XCTUnwrap(iframe.frameHolder)
        XCTAssertTrue(iframe.shadowCaster === outer, "the outer shadow stays on the node's layer")
        XCTAssertTrue(outer.superlayer === iframe.layer)
        XCTAssertEqual(outer.frame.minX, rest.minX + 200, accuracy: 0.01, "the outer shadow moves with the holder")
        XCTAssertEqual(outer.frame.minY, rest.minY, accuracy: 0.01)
        XCTAssertTrue(iframe.insetCaster?.superlayer === holder.layer, "the inset shadow is in the holder")
        session.presenter.apply(wireBatch([
            ["op": "style", "id": 7320, "style": [
                "overflow_x": "hidden", "overflow_y": "hidden",
                "box_shadow": [["o": [0.0, 8.0], "c": [0.0, 0.0, 0.0, 1.0]], ["o": [0.0, 0.0], "b": 4.0, "c": [0.0, 0.0, 0.0, 1.0], "i": true]],
            ]],
        ]))
        XCTAssertEqual(outer.frame.minX, rest.minX, accuracy: 0.01, "and back")
    }

    /// On a transformed iframe with an outer box-shadow, an authored `clip-path`
    /// or `mask-image` masks both the holder and the shadow caster in drawn
    /// coordinates (clipping the shadow outside `clip-path: inset(0)`), while an
    /// overflow clip applies only to the holder.
    func testAFramesAuthoredMaskClipsItsOuterShadowInDrawnCoordinates() throws {
        let insetZero: [String: Any] = ["commands": [
            ["M", [0.0, 0.0]], ["L", [100.0, 0.0]], ["L", [100.0, 100.0]], ["L", [0.0, 100.0]], ["Z", []],
        ]]
        let shadow: [[String: Any]] = [["o": [0.0, 12.0], "b": 0.0, "s": 0.0, "c": [255.0, 0.0, 0.0, 255.0]]]
        let shift: [Double] = [1.0, 0.0, 1.0, 1.0, 120.0, 0.0]
        let session = try page("frame-shadow-mask", [
            ["op": "create", "id": 7325, "kind": "iframe", "props": [:], "style": [
                "overflow_x": "hidden", "overflow_y": "hidden",
                "box_shadow": shadow,
                "clip_path": insetZero,
                "transform_origin": [0.0, 0.0], "transform": shift,
            ]],
            ["op": "roots", "ids": [7325]],
            ["op": "frame", "id": 7325, "x": 0.0, "y": 0.0, "w": 100.0, "h": 100.0],
        ])
        let iframe = try XCTUnwrap(session.presenter.views[7325])
        until(5) { iframe.web != nil }
        let holder = try XCTUnwrap(iframe.frameHolder)
        let outer = try XCTUnwrap(iframe.shadowCaster)
        XCTAssertNotNil(holder.layer?.mask, "holder carries clip-path")
        XCTAssertNil(iframe.layer?.mask, "node layer stays unmasked so holder is not clipped at layout bounds")
        XCTAssertNotNil(outer.authoredMask, "shadow caster carries the authored clip-path in its drawn coordinates")
        XCTAssertTrue(outer.mask?.mask === outer.authoredMask, "authored mask composes with the caster's outside cutout")

        func sampleAlpha(at point: CGPoint) throws -> UInt8 {
            let rep = try XCTUnwrap(Capture.picture(of: session.presenter.root, scale: 1))
            let color = try XCTUnwrap(rep.colorAt(x: Int(point.x), y: Int(point.y)))
            return UInt8((color.alphaComponent * 255).rounded())
        }

        // With `clip-path: inset(0)` and `translateX(120px)`, the shadow at (170, 106)
        // lies outside the authored clip and must have zero alpha.
        XCTAssertEqual(try sampleAlpha(at: CGPoint(x: 170, y: 106)), 0,
                       "clip-path: inset(0) must clip the outer shadow in drawn coordinates")

        // Removing `clip-path` while keeping `overflow: hidden` clears `authoredMask` and restores
        // the outer shadow outside the holder (overflow clip applies only to the holder, not the caster).
        session.presenter.apply(wireBatch([
            ["op": "style", "id": 7325, "style": [
                "overflow_x": "hidden", "overflow_y": "hidden",
                "box_shadow": shadow,
                "transform_origin": [0.0, 0.0], "transform": shift,
            ]],
        ]))
        XCTAssertNil(outer.authoredMask, "overflow: hidden alone installs no authored mask on caster")
        XCTAssertGreaterThan(try sampleAlpha(at: CGPoint(x: 170, y: 106)), 200,
                             "overflow: hidden alone leaves the outer shadow visible outside the holder")

        // Adding `clip-path: inset(-6px)` clips the shadow past y = 106 while keeping it at y = 103.
        let insetNeg6: [String: Any] = ["commands": [
            ["M", [-6.0, -6.0]], ["L", [106.0, -6.0]], ["L", [106.0, 106.0]], ["L", [-6.0, 106.0]], ["Z", []],
        ]]
        session.presenter.apply(wireBatch([
            ["op": "style", "id": 7325, "style": [
                "overflow_x": "hidden", "overflow_y": "hidden",
                "box_shadow": shadow,
                "clip_path": insetNeg6,
                "transform_origin": [0.0, 0.0], "transform": shift,
            ]],
        ]))
        XCTAssertNotNil(outer.authoredMask)
        XCTAssertGreaterThan(try sampleAlpha(at: CGPoint(x: 170, y: 103)), 200,
                             "inside clip-path: inset(-6px) shadow stays visible")
        XCTAssertEqual(try sampleAlpha(at: CGPoint(x: 170, y: 109)), 0,
                       "outside clip-path: inset(-6px) shadow is clipped")

        // Adding `mask-image` also installs an authored mask on the caster alongside the holder.
        session.presenter.apply(wireBatch([
            ["op": "style", "id": 7325, "style": [
                "overflow_x": "hidden", "overflow_y": "hidden",
                "box_shadow": shadow,
                "mask_image": ["linear": 90, "stops": [0, 0, 0, 0, 0, 1, 0, 0, 0, 255]],
                "transform_origin": [0.0, 0.0], "transform": shift,
            ]],
        ]))
        XCTAssertNotNil(outer.authoredMask, "mask-image installs an authored mask on caster")

        // Adding `box-shadow` AFTER `clip-path` is already installed on a holder iframe
        // must still mask the newly created `ShadowCaster`.
        session.presenter.apply(wireBatch([
            ["op": "style", "id": 7325, "style": [
                "overflow_x": "hidden", "overflow_y": "hidden",
                "clip_path": insetZero,
                "transform_origin": [0.0, 0.0], "transform": shift,
            ]],
        ]))
        XCTAssertNil(iframe.shadowCaster)
        session.presenter.apply(wireBatch([
            ["op": "style", "id": 7325, "style": [
                "overflow_x": "hidden", "overflow_y": "hidden",
                "box_shadow": shadow,
                "clip_path": insetZero,
                "transform_origin": [0.0, 0.0], "transform": shift,
            ]],
        ]))
        let added = try XCTUnwrap(iframe.shadowCaster)
        XCTAssertNotNil(added.authoredMask, "new shadowCaster inherits existing clip-path")
        XCTAssertEqual(try sampleAlpha(at: CGPoint(x: 170, y: 106)), 0,
                       "shadow added after clip-path is still clipped to zero alpha")
    }

    /// A web view a new partition made replaces the one the holder held
    /// (`WebModule.replaceView`): the emptied holder goes, so it neither paints
    /// the box again nor takes hits where it was, whether the frame is still
    /// transformed by geometry or by its layer, or not at all.
    func testAReplacedWebViewLeavesNoEmptyHolder() throws {
        let session = try page("frame-replace", [
            ["op": "create", "id": 7330, "kind": "iframe", "props": [:], "style": [
                "background_color": [1.0, 0.0, 0.0, 0.5],
                "transform_origin": [0.0, 0.0], "transform": [1.0, 0.0, 1.0, 1.0, 200.0, 0.0],
            ]],
            ["op": "roots", "ids": [7330]],
            ["op": "frame", "id": 7330, "x": 0.0, "y": 0.0, "w": 100.0, "h": 100.0],
        ])
        let iframe = try XCTUnwrap(session.presenter.views[7330])
        until(5) { iframe.web != nil }
        XCTAssertNotNil(iframe.frameHolder)
        func replace() {
            let next = NSView(frame: iframe.web?.frame ?? iframe.bounds)
            iframe.web?.removeFromSuperview()
            iframe.addSubview(next)
            iframe.web = next
        }
        let sheared = [1.0, 0.0, 1.0, 1.0, 200.0, 0.0]
        for (transform, holds) in [([1.0, 0.0, 0.0, 1.0, 0.0, 0.0], false), ([0.0, 0.0, 0.0, 0.0, 0.0, 0.0], false), (sheared, true)] {
            for list in [sheared, transform] {
                session.presenter.apply(wireBatch([
                    ["op": "style", "id": 7330, "style": ["background_color": [1.0, 0.0, 0.0, 0.5], "transform_origin": [0.0, 0.0], "transform": list]],
                ]))
            }
            XCTAssertNotNil(iframe.frameHolder, "\(transform): a holder from the sheared list")
            replace()
            let holders = iframe.subviews.filter { $0 is FrameScaleHolder }
            XCTAssertEqual(holders.count, holds ? 1 : 0, "\(transform)")
            XCTAssertTrue(holders.allSatisfy { $0 === iframe.frameHolder }, "\(transform): only the holder that holds the web view")
            XCTAssertEqual(iframe.web?.superview === iframe, !holds, "\(transform)")
        }
    }

    /// Cancelling reflections (`scale="-1 1"` with `scaleX(-1)`) have a
    /// positive composed determinant, so a listed iframe still uses
    /// `FrameScaleHolder` and delivers guest clicks where it is drawn.
    func testCancellingReflectionsOnAListedIframeUseTheHolder() throws {
        // `scaleX(-1) translateX(200px) skewX(10deg)` = [-1, 0, -tan(10deg), 1, -200, 0]
        let t = tan(10.0 * Double.pi / 180.0)
        let session = try page("frame-cancel-reflect", [
            ["op": "create", "id": 7340, "kind": "view", "style": [:]],
            ["op": "create", "id": 7341, "kind": "iframe", "props": [:], "style": [
                "transform_origin": [0.0, 0.0],
                "transform": [-1.0, 0.0, -t, 1.0, -200.0, 0.0],
            ]],
            ["op": "children", "id": 7340, "ids": [7341]],
            ["op": "roots", "ids": [7340]],
            ["op": "frame", "id": 7340, "x": 0.0, "y": 0.0, "w": 400.0, "h": 300.0],
            ["op": "frame", "id": 7341, "x": 0.0, "y": 0.0, "w": 100.0, "h": 100.0],
            ["op": "present", "id": 7341, "property": "scale", "x": -1.0, "y": 1.0],
        ])
        let root = try XCTUnwrap(session.presenter.views[7340])
        let iframe = try XCTUnwrap(session.presenter.views[7341])
        until(5) { iframe.web != nil }
        let web = try XCTUnwrap(iframe.web)
        let holder = try XCTUnwrap(iframe.frameHolder, "cancelling reflections keep a positive determinant and use the holder")
        XCTAssertEqual(holder.frame.minX, 200, accuracy: 0.01)
        XCTAssertEqual(holder.frame.width, 100, accuracy: 0.01)
        XCTAssertTrue(CATransform3DIsIdentity(iframe.layer?.transform ?? CATransform3DIdentity))
        let hit = web.convert(root.convert(NSPoint(x: 250, y: 50), to: nil), from: nil)
        XCTAssertEqual(hit.x, 50, accuracy: 0.01, "click at (250, 50) reaches guest (50, 50)")
        XCTAssertEqual(hit.y, 50, accuracy: 0.01)
    }

    /// A transformed iframe with `backdrop-filter` or `filter` keeps its upright
    /// transform in `FrameScaleHolder` so AppKit delivers clicks to the right
    /// guest DOM element, while backdrop blur, authored masks, corner curves and
    /// `BoxFilter` pictures ride the holder's layer and stay aligned with hits.
    func testTransformedIframeWithBackdropFilterOrFilterDeliversGuestClicksAndClipsMask() throws {
        // `translateX(30px) skewX(20deg)` — upright part is `translateX(30px)` (x=30..130).
        let skew = tan(20.0 * Double.pi / 180.0)
        let shift: [Double] = [1.0, 0.0, skew, 1.0, 30.0, 0.0]
        let backdrop: [[String: Any]] = [["blur": 8.0]]
        let insetTen: [String: Any] = ["commands": [
            ["M", [10.0, 10.0]], ["L", [90.0, 10.0]], ["L", [90.0, 90.0]], ["L", [10.0, 90.0]], ["Z", []],
        ]]
        // Identity colour-matrix GPU filter so `BoxFilter` snapshots the holder layer into `picture`.
        let filterProg: [String: Any] = ["p": [
            0.0, 0.0, 0.0, 0.0, 1.0,
            5.0, -1.0, -3.0, 0.0, 0.0, 10000.0, 10000.0, 0.0,
            1.0, 0.0, 0.0, 0.0, 0.0,
            0.0, 1.0, 0.0, 0.0, 0.0,
            0.0, 0.0, 1.0, 0.0, 0.0,
            0.0, 0.0, 0.0, 1.0, 0.0,
        ]]
        let baseStyle: [String: Any] = [
            "background_color": [255.0, 0.0, 0.0, 255.0],
            "transform_origin": [0.0, 0.0],
            "transform": shift,
        ]

        // Guest page with a button centered at (50, 50) (40..60) and body reporting clicks elsewhere.
        let name = "app:/tmp/frame-filter-guest-\(UUID().uuidString).html"
        let file = try XCTUnwrap(AppFiles.url(name))
        try FileManager.default.createDirectory(at: file.deletingLastPathComponent(), withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: file) }
        try Data("""
        <!doctype html><body style="margin:0;width:100px;height:100px"
          onclick="if (event.target === document.body) parent.postMessage('body:' + event.clientX + ',' + event.clientY, '*')">
        <button id="btn" style="position:fixed;left:40px;top:40px;width:20px;height:20px;border:0;padding:0;background:transparent"
          onclick="parent.postMessage('btn:' + event.clientX + ',' + event.clientY, '*')"></button>
        </body>
        """.utf8).write(to: file)

        let session = try page("frame-backdrop-filter", [
            ["op": "create", "id": 7350, "kind": "view", "style": ["background_color": [255.0, 255.0, 255.0, 255.0]]],
            ["op": "create", "id": 7351, "kind": "iframe", "props": ["src": name], "handlers": ["load", "message"], "style": baseStyle],
            ["op": "children", "id": 7350, "ids": [7351]],
            ["op": "roots", "ids": [7350]],
            ["op": "frame", "id": 7350, "x": 0.0, "y": 0.0, "w": 400.0, "h": 200.0],
            ["op": "frame", "id": 7351, "x": 0.0, "y": 0.0, "w": 100.0, "h": 100.0],
        ])
        let root = try XCTUnwrap(session.presenter.views[7350])
        let iframe = try XCTUnwrap(session.presenter.views[7351])
        let win = try XCTUnwrap(window)
        var loaded = false
        var messages: [String] = []
        session.presenter.onLoad = { if $0 == 7351 { loaded = true } }
        session.presenter.onMessage = { id, value in if id == 7351 { messages.append(value) } }
        until(15) { iframe.web != nil && loaded }
        let web = try XCTUnwrap(iframe.web as? WKWebView)
        let holder = try XCTUnwrap(iframe.frameHolder)

        var clickSeq = 0
        func clickGuest(at drawn: NSPoint, label: String) throws -> String {
            let before = messages.count
            clickSeq += 1
            let winPoint = root.convert(drawn, to: nil)
            let hitView = try XCTUnwrap(win.contentView?.hitTest(win.contentView!.convert(winPoint, from: nil)), "\(label): hit at \(drawn)")
            XCTAssertTrue(hitView === iframe || hitView === web || hitView.isDescendant(of: web), "\(label): hit reaches iframe/web")
            let down = try XCTUnwrap(NSEvent.mouseEvent(with: .leftMouseDown, location: winPoint, modifierFlags: [], timestamp: Double(clickSeq) * 0.1,
                windowNumber: win.windowNumber, context: nil, eventNumber: clickSeq * 2 - 1, clickCount: 1, pressure: 1))
            let up = try XCTUnwrap(NSEvent.mouseEvent(with: .leftMouseUp, location: winPoint, modifierFlags: [], timestamp: Double(clickSeq) * 0.1 + 0.01,
                windowNumber: win.windowNumber, context: nil, eventNumber: clickSeq * 2, clickCount: 1, pressure: 0))
            hitView.mouseDown(with: down)
            hitView.mouseUp(with: up)
            until(3) { messages.count > before }
            XCTAssertGreaterThan(messages.count, before, "\(label): guest received click at \(drawn)")
            return messages.last ?? ""
        }

        // 1. Baseline unfiltered: click at x=80 reaches guest button at x=50.
        XCTAssertEqual(holder.frame.minX, 30, accuracy: 0.01)
        XCTAssertEqual(try clickGuest(at: NSPoint(x: 80, y: 50), label: "unfiltered"), "btn:50,50")

        // 2. Adding `backdrop-filter` + `clip-path` + `-exact-continuous` keeps holder at x=30,
        // routes blur + mask + curve onto `holder.layer`, leaves `iframe.layer` unclipped, and
        // still delivers the click at x=80 to guest button at x=50 (not BODY at x=80).
        var backdropClipped = baseStyle
        backdropClipped["backdrop_filter"] = backdrop
        backdropClipped["clip_path"] = insetTen
        backdropClipped["border_radius"] = 12.0
        backdropClipped["corner_shape"] = ["apple", "apple", "apple", "apple"]
        session.presenter.apply(wireBatch([
            ["op": "style", "id": 7351, "style": backdropClipped],
        ]))
        XCTAssertEqual(holder.frame.minX, 30, accuracy: 0.01, "holder stays at x=30 under backdrop-filter")
        XCTAssertTrue(CATransform3DIsIdentity(iframe.layer?.transform ?? CATransform3DIdentity))
        XCTAssertFalse(iframe.clipsToBounds, "node layer must not clip holder under backdrop-filter")
        XCTAssertNil(iframe.layer?.backgroundFilters, "backdrop filters live on sibling stand, not node layer")
        XCTAssertNil(holder.layer?.backgroundFilters, "backdrop filters live on sibling stand, not holder layer")
        XCTAssertNil(iframe.layer?.mask, "authored mask lives on holder and stand, not node layer")
        let stand = try XCTUnwrap(iframe.backdropStand, "backdrop stand created in parent superlayer")
        XCTAssertTrue(stand.superlayer === root.layer, "backdrop stand sits in parent superlayer")
        XCTAssertNotNil(stand.backgroundFilters, "backdrop stand carries backdrop-filter")
        XCTAssertEqual(stand.masksToBounds, true, "backdrop stand masks for backdrop-filter")
        XCTAssertNotNil(stand.mask, "backdrop stand carries clip-path mask")
        XCTAssertEqual(stand.cornerCurve, .continuous, "backdrop stand keeps continuous curve")
        XCTAssertEqual(iframe.appliedMaterial, "backgroundFilters(CIGaussianBlur)")
        XCTAssertNotNil(holder.layer?.mask, "holder carries clip-path mask")
        XCTAssertEqual(try clickGuest(at: NSPoint(x: 80, y: 50), label: "backdrop-filter"), "btn:50,50",
                       "click at x=80 under backdrop-filter must hit guest button at x=50, not BODY at x=80")
        XCTAssertTrue(root.hitTest(NSPoint(x: 15, y: 50)) === root, "misses untransformed left strip (15, 50)")
        XCTAssertTrue(root.hitTest(NSPoint(x: 35, y: 50)) === root, "clip-path inset(10px) clips (35, 50)")

        // Unequal radii and `corner-shape: notch` under backdrop-filter mask `backdropStand`, not `iframe.layer`.
        var backdropUnequal = baseStyle
        backdropUnequal["backdrop_filter"] = backdrop
        backdropUnequal["border_radius_top_left"] = 20.0
        session.presenter.apply(wireBatch([
            ["op": "style", "id": 7351, "style": backdropUnequal],
        ]))
        XCTAssertNotNil(iframe.backdropStand?.mask, "unequal border-radius masks backdropStand")
        XCTAssertNil(iframe.layer?.mask)

        var backdropNotch = baseStyle
        backdropNotch["backdrop_filter"] = backdrop
        backdropNotch["border_radius"] = 20.0
        backdropNotch["corner_shape"] = ["-inf", "-inf", "-inf", "-inf"]
        session.presenter.apply(wireBatch([
            ["op": "style", "id": 7351, "style": backdropNotch],
        ]))
        XCTAssertNotNil(iframe.backdropStand?.mask, "corner-shape: notch masks backdropStand")
        XCTAssertNil(iframe.layer?.mask)

        // 3. Clearing `backdrop-filter` removes `backdropStand` cleanly.
        session.presenter.apply(wireBatch([
            ["op": "style", "id": 7351, "style": baseStyle],
        ]))
        XCTAssertNil(iframe.backdropStand)
        XCTAssertEqual(iframe.appliedMaterial, "none")
        XCTAssertEqual(holder.layer?.masksToBounds, false)

        // 4. Switching to `filter` + `clip-path`: holder stays at x=30, guest clicks at x=80 still hit
        // guest button at x=50, `BoxFilter.picture` sits in `iframe.layer` at holder's frame, and
        // `Capture.picture` paints red at (80, 50), clips at (35, 5), and leaves (10, 50) white.
        var filteredStyle = baseStyle
        filteredStyle["clip_path"] = insetTen
        filteredStyle["filter"] = filterProg
        session.presenter.apply(wireBatch([
            ["op": "style", "id": 7351, "style": filteredStyle],
        ]))
        until(5) { session.presenter.boxFilters?.drawing != true }
        XCTAssertTrue(iframe.hasBoxFilter)
        XCTAssertEqual(holder.frame.minX, 30, accuracy: 0.01, "holder stays at x=30 under filter")
        XCTAssertTrue(CATransform3DIsIdentity(iframe.layer?.transform ?? CATransform3DIdentity))
        XCTAssertEqual(try clickGuest(at: NSPoint(x: 80, y: 50), label: "filter"), "btn:50,50",
                       "click at x=80 under filter must hit guest button at x=50")
        let picture = try XCTUnwrap(iframe.boxFilter?.picture)
        XCTAssertTrue(picture.superlayer === iframe.layer, "BoxFilter picture stands inside iframe.layer above holder")
        web.isHidden = true
        defer { web.isHidden = false }
        let shot = try XCTUnwrap(Capture.picture(of: root, scale: 1))
        let drawnColor = try XCTUnwrap(shot.colorAt(x: 80, y: 50))
        XCTAssertGreaterThan(drawnColor.redComponent, 0.9, "filtered iframe paints red at (80, 50), not blank")
        XCTAssertLessThan(drawnColor.greenComponent, 0.1)
        let clippedCorner = try XCTUnwrap(shot.colorAt(x: 35, y: 5))
        XCTAssertGreaterThan(clippedCorner.greenComponent, 0.9, "clip-path clips filtered picture at (35, 5)")
        let oldColor = try XCTUnwrap(shot.colorAt(x: 10, y: 50))
        XCTAssertGreaterThan(oldColor.greenComponent, 0.9, "untransformed strip (10, 50) stays white")

        // 4b. Scaling a filtered holder (`translateX(30px) scale(2) skewX(20deg)`) keeps guest clicks
        // aligned (`(130, 100)` -> guest `(50, 50)`) and paints the scaled filtered picture at `(130, 100)`.
        var scaledFiltered = filteredStyle
        scaledFiltered["transform"] = [2.0, 0.0, 2.0 * skew, 2.0, 30.0, 0.0]
        web.isHidden = false
        session.presenter.apply(wireBatch([
            ["op": "style", "id": 7351, "style": scaledFiltered],
        ]))
        until(5) { session.presenter.boxFilters?.drawing != true }
        XCTAssertEqual(holder.frame, NSRect(x: 30, y: 0, width: 200, height: 200), "holder scales to 200x200 at x=30")
        XCTAssertEqual(try clickGuest(at: NSPoint(x: 130, y: 100), label: "scaled-filter"), "btn:50,50",
                       "click at (130, 100) on 2x filtered iframe reaches guest button at (50, 50)")
        web.isHidden = true
        let scaledShot = try XCTUnwrap(Capture.picture(of: root, scale: 1))
        let scaledColor = try XCTUnwrap(scaledShot.colorAt(x: 130, y: 100))
        XCTAssertGreaterThan(scaledColor.redComponent, 0.9, "2x filtered iframe paints red at (130, 100)")
        let scaledClipped = try XCTUnwrap(scaledShot.colorAt(x: 40, y: 10))
        XCTAssertGreaterThan(scaledClipped.greenComponent, 0.9, "clip-path inset(10px) scales to 20px at (40, 10)")
        web.isHidden = false

        // 5. Clearing `filter` restores `clip-path` mask on `holder.layer` cleanly.
        var clippedBase = baseStyle
        clippedBase["clip_path"] = insetTen
        session.presenter.apply(wireBatch([
            ["op": "style", "id": 7351, "style": clippedBase],
        ]))
        XCTAssertFalse(iframe.hasBoxFilter)
        XCTAssertEqual(holder.frame.minX, 30, accuracy: 0.01)
        XCTAssertNotNil(holder.layer?.mask, "clearing filter restores clip-path on holder")
        XCTAssertNil(iframe.layer?.mask)

        // 6. An iframe created initially with `backdrop-filter` + `transform` (before `web` attaches)
        // migrates `backgroundFilters` and clears `clipsToBounds` when `web` attaches and adopts a holder.
        session.presenter.apply(wireBatch([
            ["op": "create", "id": 7352, "kind": "iframe", "props": [:], "style": backdropClipped],
            ["op": "children", "id": 7350, "ids": [7351, 7352]],
            ["op": "frame", "id": 7352, "x": 0.0, "y": 100.0, "w": 100.0, "h": 100.0],
        ]))
        let iframe2 = try XCTUnwrap(session.presenter.views[7352])
        until(5) { iframe2.web != nil }
        let holder2 = try XCTUnwrap(iframe2.frameHolder, "initial backdrop-filter adopts holder once web attaches")
        XCTAssertEqual(holder2.frame.minX, 30, accuracy: 0.01)
        XCTAssertFalse(iframe2.clipsToBounds)
        XCTAssertNil(iframe2.layer?.backgroundFilters)
        XCTAssertNil(holder2.layer?.backgroundFilters)
        XCTAssertNotNil(iframe2.backdropStand?.backgroundFilters)
        XCTAssertNotNil(iframe2.backdropStand?.mask)
        XCTAssertEqual(iframe2.appliedMaterial, "backgroundFilters(CIGaussianBlur)")
        XCTAssertNotNil(holder2.layer?.mask)

        // 7. An iframe created initially with `filter` + `transform` (before `web` attaches) migrates
        // `BoxFilter.picture` onto `holder.layer` when `web` attaches and paints red at (80, 150).
        session.presenter.apply(wireBatch([
            ["op": "create", "id": 7353, "kind": "iframe", "props": [:], "style": filteredStyle],
            ["op": "children", "id": 7350, "ids": [7351, 7353]],
            ["op": "frame", "id": 7353, "x": 0.0, "y": 100.0, "w": 100.0, "h": 100.0],
        ]))
        let iframe3 = try XCTUnwrap(session.presenter.views[7353])
        Capture.prepareBackingLayers(of: root)
        iframe3.renderFilter()
        until(5) { iframe3.web != nil && session.presenter.boxFilters?.drawing != true }
        let holder3 = try XCTUnwrap(iframe3.frameHolder, "initial filter adopts holder once web attaches")
        XCTAssertEqual(holder3.frame.minX, 30, accuracy: 0.01)
        XCTAssertNil(iframe3.layer?.mask, "hide mask moved off node layer onto holder")
        let picture3 = try XCTUnwrap(iframe3.boxFilter?.picture)
        XCTAssertTrue(picture3.superlayer === iframe3.layer, "picture migrated into iframe3.layer above holder")
        iframe3.web?.isHidden = true
        defer { iframe3.web?.isHidden = false }
        let shot3 = try XCTUnwrap(Capture.picture(of: root, scale: 1))
        let drawn3 = try XCTUnwrap(shot3.colorAt(x: 80, y: 150))
        XCTAssertGreaterThan(drawn3.redComponent, 0.9, "async-attached filtered iframe paints red at (80, 150)")
    }

    /// Single reflections (`matrix(-1,0,0,1,100,0)`, `scaleY(-1)`) stay in
    /// `FrameScaleHolder` so guest DOM clicks reach mirrored off-center buttons;
    /// `backgroundMaterial` moves with the holder across attachment and updates;
    /// and `backdrop-filter` blurs earlier siblings via `BackdropStand` in
    /// `CARenderer` both while transformed and after clearing to identity.
    func testReflectedIframeMaterialAndBackdropBlurPixels() throws {
        // Off-center button at (20, 50) (left: 10..30, top: 40..60) and top button at (20, 20) (top: 10..30).
        let name = "app:/tmp/frame-reflect-\(UUID().uuidString).html"
        let file = try XCTUnwrap(AppFiles.url(name))
        try FileManager.default.createDirectory(at: file.deletingLastPathComponent(), withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: file) }
        try Data("""
        <!doctype html><body style="margin:0;width:100px;height:100px"
          onclick="if (event.target === document.body) parent.postMessage('body:' + event.clientX + ',' + event.clientY, '*')">
        <button id="left" style="position:fixed;left:10px;top:40px;width:20px;height:20px;border:0;padding:0"
          onclick="parent.postMessage('left:' + event.clientX + ',' + event.clientY, '*')"></button>
        <button id="top" style="position:fixed;left:10px;top:10px;width:20px;height:20px;border:0;padding:0"
          onclick="parent.postMessage('top:' + event.clientX + ',' + event.clientY, '*')"></button>
        </body>
        """.utf8).write(to: file)

        let session = try page("frame-reflect-mat", [
            ["op": "create", "id": 7360, "kind": "view", "style": [:]],
            ["op": "create", "id": 7361, "kind": "view", "style": ["background_color": [255.0, 0.0, 0.0, 255.0]]],
            ["op": "create", "id": 7362, "kind": "view", "style": ["background_color": [0.0, 255.0, 0.0, 255.0]]],
            ["op": "create", "id": 7363, "kind": "iframe", "props": ["src": name], "handlers": ["load", "message"], "style": [
                "transform_origin": [0.0, 0.0],
                "transform": [-1.0, 0.0, 0.0, 1.0, 100.0, 0.0],
            ]],
            ["op": "children", "id": 7360, "ids": [7361, 7362, 7363]],
            ["op": "roots", "ids": [7360]],
            ["op": "frame", "id": 7360, "x": 0.0, "y": 0.0, "w": 300.0, "h": 150.0],
            ["op": "frame", "id": 7361, "x": 0.0, "y": 0.0, "w": 100.0, "h": 100.0],
            ["op": "frame", "id": 7362, "x": 100.0, "y": 0.0, "w": 100.0, "h": 100.0],
            ["op": "frame", "id": 7363, "x": 0.0, "y": 0.0, "w": 100.0, "h": 100.0],
        ])
        let root = try XCTUnwrap(session.presenter.views[7360])
        let iframe = try XCTUnwrap(session.presenter.views[7363])
        let win = try XCTUnwrap(window)
        var loaded = false
        var messages: [String] = []
        session.presenter.onLoad = { if $0 == 7363 { loaded = true } }
        session.presenter.onMessage = { id, value in if id == 7363 { messages.append(value) } }
        until(15) { iframe.web != nil && loaded }
        let web = try XCTUnwrap(iframe.web)
        let holder = try XCTUnwrap(iframe.frameHolder, "single X reflection stays in FrameScaleHolder")
        XCTAssertTrue(holder.mirrored)
        XCTAssertTrue(CATransform3DIsIdentity(iframe.layer?.transform ?? CATransform3DIdentity))

        var seq = 0
        func click(at p: NSPoint, _ label: String) throws -> String {
            let before = messages.count
            seq += 1
            let wp = root.convert(p, to: nil)
            let hit = try XCTUnwrap(win.contentView?.hitTest(win.contentView!.convert(wp, from: nil)), label)
            XCTAssertTrue(hit === web || hit.isDescendant(of: web), "\(label): hit reaches web")
            let down = try XCTUnwrap(NSEvent.mouseEvent(with: .leftMouseDown, location: wp, modifierFlags: [], timestamp: Double(seq) * 0.1,
                windowNumber: win.windowNumber, context: nil, eventNumber: seq * 2 - 1, clickCount: 1, pressure: 1))
            let up = try XCTUnwrap(NSEvent.mouseEvent(with: .leftMouseUp, location: wp, modifierFlags: [], timestamp: Double(seq) * 0.1 + 0.01,
                windowNumber: win.windowNumber, context: nil, eventNumber: seq * 2, clickCount: 1, pressure: 0))
            hit.mouseDown(with: down); hit.mouseUp(with: up)
            until(3) { messages.count > before }
            return messages.last ?? ""
        }
        // 1. X-reflected button at guest x=20 draws at x=80 and takes clicks there.
        XCTAssertEqual(try click(at: NSPoint(x: 80, y: 50), "reflectX button"), "left:20,50")
        XCTAssertEqual(try click(at: NSPoint(x: 20, y: 50), "reflectX body"), "body:80,50")

        // Y-reflected button at guest (20, 20) draws at (20, 80) and takes clicks there.
        session.presenter.apply(wireBatch([
            ["op": "style", "id": 7363, "style": ["transform_origin": [0.0, 0.0], "transform": [1.0, 0.0, 0.0, -1.0, 0.0, 100.0]]],
        ]))
        XCTAssertTrue(holder.mirrored)
        XCTAssertEqual(try click(at: NSPoint(x: 20, y: 80), "reflectY button"), "top:20,20")

        // 2. `backgroundMaterial="regular"` on a shifted+skewed iframe tracks holder geometry across attach and changes.
        let skew3 = tan(3.0 * Double.pi / 180.0)
        session.presenter.apply(wireBatch([
            ["op": "props", "id": 7363, "set": ["src": name, "backgroundMaterial": "regular"], "clear": []],
            ["op": "style", "id": 7363, "style": ["transform_origin": [0.0, 0.0], "transform": [1.0, 0.0, skew3, 1.0, 120.0, 0.0]]],
        ]))
        XCTAssertFalse(holder.mirrored)
        let mat1 = try XCTUnwrap(iframe.materialView)
        let mat1InRoot = mat1.convert(mat1.bounds, to: root)
        let webInRoot = web.convert(web.bounds, to: root)
        XCTAssertEqual(mat1InRoot.minX, 120, accuracy: 0.01, "material moves with holder to x=120")
        XCTAssertEqual(mat1InRoot.maxX, 220, accuracy: 0.01)
        XCTAssertEqual(mat1InRoot, webInRoot, "material aligns with web view")
        XCTAssertTrue(iframe.appliedMaterial.hasPrefix("NSVisualEffectView("), iframe.appliedMaterial)
        // Changing material after attachment keeps holder geometry.
        session.presenter.apply(wireBatch([
            ["op": "props", "id": 7363, "set": ["src": name, "backgroundMaterial": "ultra-thin"], "clear": []],
        ]))
        let mat2 = try XCTUnwrap(iframe.materialView)
        XCTAssertEqual(mat2.convert(mat2.bounds, to: root).minX, 120, accuracy: 0.01, "updated material stays at x=120")
        XCTAssertEqual(try XCTUnwrap(iframe.materialContent).convert(iframe.materialContent!.bounds, to: root).minX, 120, accuracy: 0.01)

        // 3. `backdrop-filter="blur(12px)"` blurs earlier red/green siblings across x=100 in `CARenderer`,
        // reports `appliedMaterial`, covers focus rings at the holder's drawn rect, and stays blurred after transform clears.
        let skew20 = tan(20.0 * Double.pi / 180.0)
        session.presenter.apply(wireBatch([
            ["op": "props", "id": 7363, "set": ["src": name], "clear": ["backgroundMaterial"]],
            ["op": "frame", "id": 7363, "x": 20.0, "y": 0.0, "w": 100.0, "h": 100.0],
            ["op": "style", "id": 7363, "style": [
                "transform_origin": [0.0, 0.0],
                "transform": [1.0, 0.0, skew20, 1.0, 30.0, 0.0],
                "backdrop_filter": [["blur": 12.0]],
            ]],
        ]))
        XCTAssertEqual(iframe.appliedMaterial, "backgroundFilters(CIGaussianBlur)")
        let redView = try XCTUnwrap(session.presenter.views[7361])
        XCTAssertTrue(redView.ringCovered(NSRect(x: 60, y: 40, width: 20, height: 20)), "covers ring inside holder x=50..150")
        XCTAssertFalse(redView.ringCovered(NSRect(x: 10, y: 40, width: 20, height: 20)), "does not cover untransformed strip x=10..30")
        win.displayIfNeeded()
        iframe.followBackdropStand()

        func renderBackdropPixels(_ hostLayer: CALayer) throws -> [UInt8] {
            let device = try XCTUnwrap(MTLCreateSystemDefaultDevice())
            let queue = try XCTUnwrap(device.makeCommandQueue())
            let w = 200, h = 100
            let desc = MTLTextureDescriptor.texture2DDescriptor(pixelFormat: .bgra8Unorm, width: w, height: h, mipmapped: false)
            desc.usage = [.renderTarget, .shaderRead]
            desc.storageMode = .shared
            let tex = try XCTUnwrap(device.makeTexture(descriptor: desc))
            // Detach temporarily so CARenderer renders the live layer tree including backgroundFilters.
            let oldSuper = hostLayer.superlayer
            let oldIdx = oldSuper?.sublayers?.firstIndex(where: { $0 === hostLayer })
            hostLayer.removeFromSuperlayer()
            defer {
                if let oldSuper {
                    if let oldIdx, oldIdx <= (oldSuper.sublayers?.count ?? 0) { oldSuper.insertSublayer(hostLayer, at: UInt32(oldIdx)) }
                    else { oldSuper.addSublayer(hostLayer) }
                }
            }
            let r = CARenderer(mtlTexture: tex, options: [kCARendererMetalCommandQueue: queue])
            r.layer = hostLayer
            r.bounds = CGRect(x: 0, y: 0, width: w, height: h)
            CATransaction.flush()
            r.beginFrame(atTime: CACurrentMediaTime(), timeStamp: nil)
            r.addUpdate(CGRect(x: 0, y: 0, width: w, height: h))
            r.render()
            r.endFrame()
            let cb = try XCTUnwrap(queue.makeCommandBuffer())
            cb.commit(); cb.waitUntilCompleted()
            var bytes = [UInt8](repeating: 0, count: w * h * 4)
            tex.getBytes(&bytes, bytesPerRow: w * 4, from: MTLRegionMake2D(0, 0, w, h), mipmapLevel: 0)
            return bytes
        }
        func rg(_ bytes: [UInt8], x: Int, y: Int) -> (Int, Int) {
            let i = (y * 200 + x) * 4
            return (Int(bytes[i + 2]), Int(bytes[i + 1]))
        }

        web.isHidden = true
        defer { web.isHidden = false }
        let rootLayer = try XCTUnwrap(root.layer)
        let blurred = try renderBackdropPixels(rootLayer)
        let outside = rg(blurred, x: 45, y: 50)
        let leftEdge = rg(blurred, x: 95, y: 50)
        let rightEdge = rg(blurred, x: 105, y: 50)
        XCTAssertGreaterThan(outside.0, 230, "outside holder (x=45) stays sharp red: \(outside)")
        XCTAssertLessThan(outside.1, 60, "outside holder (x=45) stays unblurred: \(outside)")
        XCTAssertGreaterThan(leftEdge.1, 80, "inside holder at x=95 blends green across seam: \(leftEdge)")
        XCTAssertGreaterThan(rightEdge.0, 60, "inside holder at x=105 blends red across seam: \(rightEdge)")

        // Clearing `transform` to `none` (while `FrameScaleHolder` stays at identity) keeps blurring x=50..150? Frame is x=50..150!
        session.presenter.apply(wireBatch([
            ["op": "frame", "id": 7363, "x": 50.0, "y": 0.0, "w": 100.0, "h": 100.0],
            ["op": "style", "id": 7363, "style": ["backdrop_filter": [["blur": 12.0]]]],
        ]))
        win.displayIfNeeded()
        iframe.followBackdropStand()
        let blurredIdentity = try renderBackdropPixels(rootLayer)
        XCTAssertGreaterThan(rg(blurredIdentity, x: 95, y: 50).1, 80, "retaining identity holder still blurs across x=100")
        XCTAssertGreaterThan(rg(blurredIdentity, x: 105, y: 50).0, 60, "retaining identity holder still blurs across x=100")
    }

    /// A filtered `FrameScaleHolder` iframe includes its outer `box-shadow` in
    /// the filter group (and clips overflow on `clipView` without clipping the
    /// shadow), uncasts `node.layer` on async lone `drop-shadow()` adoption, and
    /// keeps `boxFilter.picture.zPosition == 0` under negative `z-index`.
    func testFilteredIframeOuterShadowDropShadowHandoffAndNegativeZIndex() throws {
        let skew3 = tan(3.0 * Double.pi / 180.0)
        let shift120: [Double] = [1.0, 0.0, skew3, 1.0, 120.0, 0.0]
        let insetZero: [String: Any] = ["commands": [
            ["M", [0.0, 0.0]], ["L", [100.0, 0.0]], ["L", [100.0, 100.0]], ["L", [0.0, 100.0]], ["Z", []],
        ]]
        let redShadow: [[String: Any]] = [["o": [0.0, 12.0], "b": 0.0, "s": 0.0, "c": [255.0, 0.0, 0.0, 255.0]]]
        // `opacity(0)` component-transfer filter program.
        let opacityZero: [String: Any] = ["p": [
            0.0, 0.0, 0.0, 0.0, 1.0,
            9.0, -1.0, -3.0, -1e6, -1e6, 2e6, 2e6, 0.0,
            0.0, 0.0, 0.0, 1.0, 2.0, 0.0, 0.0,
        ]]
        // `grayscale(1)` color-matrix filter program (Rec.709 / Filter Effects 1 weights).
        let grayscaleOne: [String: Any] = ["p": [
            0.0, 0.0, 0.0, 0.0, 1.0,
            5.0, -1.0, -3.0, -1e6, -1e6, 2e6, 2e6, 0.0,
            0.2126, 0.7152, 0.0722, 0.0, 0.0,
            0.2126, 0.7152, 0.0722, 0.0, 0.0,
            0.2126, 0.7152, 0.0722, 0.0, 0.0,
            0.0, 0.0, 0.0, 1.0, 0.0,
        ]]
        // Lone `drop-shadow(0px 4px 8px red)` program (opcode 6 = feDropShadow, σ = 4).
        let dropShadowRed: [String: Any] = ["p": [
            -12.0, -12.0, 24.0, 28.0, 1.0,
            6.0, -1.0, -3.0, -12.0, -12.0, 24.0, 28.0, 0.0,
            4.0, 4.0, 0.0, 4.0, 1.0, 0.0, 0.0, 1.0,
        ]]

        let session = try page("frame-filtered-shadow", [
            ["op": "create", "id": 7370, "kind": "view", "style": ["background_color": [255.0, 255.0, 255.0, 255.0]]],
            ["op": "create", "id": 7371, "kind": "iframe", "props": [:], "style": [
                "background_color": [0.0, 0.0, 255.0, 255.0],
                "transform_origin": [0.0, 0.0],
                "transform": shift120,
                "box_shadow": redShadow,
                "clip_path": insetZero,
                "filter": opacityZero,
            ]],
            ["op": "create", "id": 7372, "kind": "view", "style": [:]],
            ["op": "children", "id": 7370, "ids": [7371, 7372]],
            ["op": "rank", "id": 7371, "rank": -1],
            ["op": "rank", "id": 7372, "rank": 1],
            ["op": "roots", "ids": [7370]],
            ["op": "frame", "id": 7370, "x": 0.0, "y": 0.0, "w": 300.0, "h": 160.0],
            ["op": "frame", "id": 7371, "x": 0.0, "y": 0.0, "w": 100.0, "h": 100.0],
            ["op": "frame", "id": 7372, "x": 0.0, "y": 0.0, "w": 10.0, "h": 10.0],
        ])
        let root = try XCTUnwrap(session.presenter.views[7370])
        let iframe = try XCTUnwrap(session.presenter.views[7371])
        until(5) { iframe.web != nil && session.presenter.boxFilters?.drawing != true }
        let holder = try XCTUnwrap(iframe.frameHolder)
        iframe.web?.isHidden = true
        defer { iframe.web?.isHidden = false }

        // 1. Negative `z-index` ranks `iframe.layer` below siblings while keeping `picture.zPosition == 0` inside `iframe.layer`.
        XCTAssertLessThan(iframe.layer?.zPosition ?? 0, 0)
        XCTAssertEqual(iframe.boxFilter?.picture.zPosition ?? -1, 0, "picture inside iframe.layer stays at zPosition 0")
        XCTAssertTrue(iframe.shadowCaster?.superlayer === holder.layer, "outer shadow moves into holder under filter")

        // 2. `filter="opacity(0)"` hides both the iframe AND its red outer shadow completely.
        let invisible = try XCTUnwrap(Capture.picture(of: root, scale: 1))
        for pt in [(170, 50), (170, 106), (50, 106)] {
            let c = try XCTUnwrap(invisible.colorAt(x: pt.0, y: pt.1))
            XCTAssertGreaterThan(c.redComponent, 0.95, "opacity(0) leaves white at \(pt)")
            XCTAssertGreaterThan(c.greenComponent, 0.95, "opacity(0) leaves no red shadow at \(pt)")
            XCTAssertGreaterThan(c.blueComponent, 0.95, "opacity(0) leaves no blue box at \(pt)")
        }

        // 3. `filter="grayscale(1)"` + `overflow="hidden"` (without `clip-path`) filters the red outer shadow to gray
        // without clipping it via overflow (`clipView` holds overflow clipping).
        session.presenter.apply(wireBatch([
            ["op": "style", "id": 7371, "style": [
                "background_color": [0.0, 0.0, 255.0, 255.0],
                "overflow_x": "hidden", "overflow_y": "hidden", "border_radius": 12.0,
                "transform_origin": [0.0, 0.0], "transform": shift120,
                "box_shadow": redShadow,
                "filter": grayscaleOne,
            ]],
        ]))
        until(5) { session.presenter.boxFilters?.drawing != true }
        XCTAssertNotNil(holder.clipView, "overflow + box-shadow + filter clips content on inner clipView")
        XCTAssertEqual(holder.layer?.masksToBounds, false, "holder.layer stays unclipped so outer shadow enters filter")
        let grayShot = try XCTUnwrap(Capture.picture(of: root, scale: 1))
        let shadowPx = try XCTUnwrap(grayShot.colorAt(x: 170, y: 106))
        XCTAssertLessThan(shadowPx.redComponent, 0.8, "gray outer shadow is visible (not white/clipped) at (170, 106)")
        XCTAssertEqual(shadowPx.redComponent, shadowPx.greenComponent, accuracy: 0.05, "red shadow turned gray")
        XCTAssertEqual(shadowPx.greenComponent, shadowPx.blueComponent, accuracy: 0.05, "red shadow turned gray")

        // Adding `clip-path="inset(0)"` clips the filtered gray outer shadow cleanly.
        session.presenter.apply(wireBatch([
            ["op": "style", "id": 7371, "style": [
                "background_color": [0.0, 0.0, 255.0, 255.0],
                "overflow_x": "hidden", "overflow_y": "hidden", "border_radius": 12.0,
                "transform_origin": [0.0, 0.0], "transform": shift120,
                "box_shadow": redShadow,
                "clip_path": insetZero,
                "filter": grayscaleOne,
            ]],
        ]))
        until(5) { session.presenter.boxFilters?.drawing != true }
        let clippedGray = try XCTUnwrap(Capture.picture(of: root, scale: 1))
        let clippedPx = try XCTUnwrap(clippedGray.colorAt(x: 170, y: 106))
        XCTAssertGreaterThan(clippedPx.greenComponent, 0.95, "clip-path clips filtered outer shadow at (170, 106)")

        // Clearing `filter` restores `shadowCaster` onto `iframe.layer` with its authored mask and dissolves `clipView`.
        session.presenter.apply(wireBatch([
            ["op": "style", "id": 7371, "style": [
                "background_color": [0.0, 0.0, 255.0, 255.0],
                "overflow_x": "hidden", "overflow_y": "hidden", "border_radius": 12.0,
                "transform_origin": [0.0, 0.0], "transform": shift120,
                "box_shadow": redShadow,
                "clip_path": insetZero,
            ]],
        ]))
        XCTAssertNil(holder.clipView)
        XCTAssertTrue(iframe.shadowCaster?.superlayer === iframe.layer)
        XCTAssertNotNil(iframe.shadowCaster?.authoredMask)

        // 4. Adopting `FrameScaleHolder` while lone `filter="drop-shadow(...)"` is active
        // uncasts `node.layer.shadowOpacity` before casting on `holder.layer`.
        let skew20 = tan(20.0 * Double.pi / 180.0)
        session.presenter.apply(wireBatch([
            ["op": "create", "id": 7373, "kind": "iframe", "props": [:], "style": [
                "filter": dropShadowRed,
            ]],
            ["op": "children", "id": 7370, "ids": [7371, 7372, 7373]],
            ["op": "frame", "id": 7373, "x": 0.0, "y": 0.0, "w": 100.0, "h": 100.0],
        ]))
        let dropIframe = try XCTUnwrap(session.presenter.views[7373])
        until(5) { dropIframe.web != nil }
        XCTAssertNil(dropIframe.frameHolder, "identity iframe starts without FrameScaleHolder")
        XCTAssertGreaterThan(dropIframe.layer?.shadowOpacity ?? 0, 0.9, "pre-adoption lone drop-shadow casts on node.layer")
        session.presenter.apply(wireBatch([
            ["op": "style", "id": 7373, "style": [
                "transform_origin": [0.0, 0.0],
                "transform": [1.0, 0.0, skew20, 1.0, 30.0, 0.0],
                "filter": dropShadowRed,
            ]],
        ]))
        let dropHolder = try XCTUnwrap(dropIframe.frameHolder, "transform adopts FrameScaleHolder")
        XCTAssertEqual(dropIframe.layer?.shadowOpacity ?? -1, 0, "adopting holder clears node.layer.shadowOpacity")
        XCTAssertGreaterThan(dropHolder.layer?.shadowOpacity ?? 0, 0.9, "lone drop-shadow now casts on holder.layer")
        session.presenter.apply(wireBatch([
            ["op": "style", "id": 7373, "style": ["transform_origin": [0.0, 0.0], "transform": [1.0, 0.0, skew20, 1.0, 30.0, 0.0]]],
        ]))
        XCTAssertEqual(dropIframe.layer?.shadowOpacity ?? -1, 0)
        XCTAssertEqual(dropHolder.layer?.shadowOpacity ?? -1, 0)
    }
}
#endif
