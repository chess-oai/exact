#if os(iOS)
import UIKit
import XCTest
@testable import ExactKit
@testable import ExactNavigation
@testable import ExactFlights
@testable import ExactImages

/// LLP 1013.000 D4 on UIKit: a flying image moves in points from where its
/// leaver drew it to where it draws, the flight layer is above every ranked
/// sibling of its presentation root, and a flight from an overlay above the
/// routes into a route flies above that overlay.
final class FlightsIOSTests: XCTestCase {
    private var window: UIWindow!
    override func tearDown() { window?.isHidden = true; window = nil; super.tearDown() }
    private func presenter() -> Presenter {
        let p = Presenter()
        let scene = UIApplication.shared.connectedScenes.first as? UIWindowScene
        window = scene.map { UIWindow(windowScene: $0) } ?? UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 800))
        window.frame = CGRect(x: 0, y: 0, width: 400, height: 800)
        p.viewport.frame = window.bounds
        window.addSubview(p.viewport)
        window.makeKeyAndVisible()
        return p
    }

    func testAFlightDoesNotStoreAnEmptyPanelsTemporaryAccessibilitySuppression() throws {
        for authoredHidden in [false, true] {
            let p = presenter()
            p.apply(wireBatch([
                ["op": "create", "id": 1, "kind": "view", "props": ["testId": "root"]],
                ["op": "create", "id": 2, "kind": "view", "props": ["testId": "panel", "accessibilityRole": "tabpanel"]],
                ["op": "children", "id": 1, "ids": [2]], ["op": "roots", "ids": [1]],
                ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
                ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 200.0, "h": 300.0]]))
            let panel = try XCTUnwrap(p.views[2])
            panel.accessibilityElementsHidden = authoredHidden
            p.navigationHost.tabPanels = [panel.id]
            XCTAssertTrue(panel.accessibilityElementsHidden)
            let flight = Flight(id: panel.id, source: FlightSource(rect: panel.convert(panel.bounds, to: nil), radius: 0))
            p.flights[panel.id] = flight
            p.flightsBatchApplied()
            XCTAssertTrue(p.isFlying(panel))
            XCTAssertTrue(panel.accessibilityElementsHidden, "a flying view stays suppressed")
            p.landFlight(flight)
            XCTAssertFalse(p.isFlying(panel))
            XCTAssertTrue(panel.accessibilityElementsHidden, "the landed empty shell stays suppressed")
            panel.addSubview(UILabel())
            XCTAssertEqual(panel.accessibilityElementsHidden, authoredHidden, "landing restores the stored setting")
        }
    }

    /// A photo whose thumbnail is `cover` in a 326×245 box opens into a
    /// `contain` 402×874 box (Signal Clone's viewer). Each end is exactly
    /// its own drawing, and between them the drawn rectangle is the straight
    /// mix of the two: never taller than both ends, as the mix of fractions
    /// was (377 pt mid-flight against 245 and 301).
    func testAFlyingImageMovesInPointsBetweenItsTwoDrawings() {
        let from = CGSize(width: 326, height: 245), to = CGSize(width: 402, height: 874)
        let a = CGRect(x: (from.width - from.height * 4 / 3) / 2, y: 0, width: from.height * 4 / 3, height: from.height)
        let b = CGRect(x: 0, y: (to.height - to.width * 3 / 4) / 2, width: to.width, height: to.width * 3 / 4)
        let start = CGRect(x: a.minX / from.width, y: 0, width: a.width / from.width, height: 1)
        let end = CGRect(x: 0, y: b.minY / to.height, width: 1, height: b.height / to.height)
        func close(_ r: CGRect, _ s: CGRect, _ what: String) {
            XCTAssertEqual(r.minX, s.minX, accuracy: 0.01, what); XCTAssertEqual(r.minY, s.minY, accuracy: 0.01, what)
            XCTAssertEqual(r.width, s.width, accuracy: 0.01, what); XCTAssertEqual(r.height, s.height, accuracy: 0.01, what)
        }
        close(Presenter.flightImage(from: from, fit: start, to: to, fit: end, progress: 0), a, "frame 0 is the leaver's drawing")
        close(Presenter.flightImage(from: from, fit: start, to: to, fit: end, progress: 1), b, "the last frame is the arriver's")
        for p in stride(from: CGFloat(0.1), through: 0.9, by: 0.1) {
            let r = Presenter.flightImage(from: from, fit: start, to: to, fit: end, progress: p)
            XCTAssertEqual(r.height, a.height + (b.height - a.height) * p, accuracy: 0.01, "height is linear at \(p)")
            XCTAssertEqual(r.width, a.width + (b.width - a.width) * p, accuracy: 0.01, "width is linear at \(p)")
            XCTAssertLessThanOrEqual(r.height, max(a.height, b.height) + 0.01, "no bulge at \(p)")
        }
        // A spring's overshoot carries the drawing past the end, as it does the box.
        let over = Presenter.flightImage(from: from, fit: start, to: to, fit: end, progress: 1.05)
        XCTAssertEqual(over.width, b.width + (b.width - a.width) * 0.05, accuracy: 0.01)
    }

    // Every node carries a testId, so none is drawn as a flat leaf of its
    // parent (FlatLeavesIOS): a flight needs views.
    /// Two views, the leaver a root child and the arriver's parent placed in
    /// `container`: the leaver flies into the arriver at progress 0.5.
    private func fly(_ p: Presenter, into container: (NodeView) -> Void) throws -> UIView {
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "props": ["testId": "n1"]],
            ["op": "create", "id": 2, "kind": "view", "props": ["testId": "n2"], "style": ["background_color": [255, 0, 0, 255]]],
            ["op": "create", "id": 3, "kind": "view", "props": ["testId": "n3"]],
            ["op": "children", "id": 1, "ids": [2, 3]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 100.0, "w": 400.0, "h": 300.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0]]))
        container(try XCTUnwrap(p.views[3]))
        p.apply(wireBatch([
            ["op": "flight", "id": 4, "from": 2],
            ["op": "destroy", "id": 2],
            ["op": "create", "id": 4, "kind": "view", "props": ["testId": "n4"], "style": ["background_color": [0, 0, 255, 255]]],
            ["op": "children", "id": 3, "ids": [4]],
            ["op": "frame", "id": 4, "x": 20.0, "y": 500.0, "w": 200.0, "h": 150.0],
            ["op": "present", "id": 4, "property": "flight", "x": 0.5, "y": 0.0]]))
        RunLoop.main.run(until: Date().addingTimeInterval(0.05))
        let arriver = try XCTUnwrap(p.views[4])
        // Not an image: it flies scaled in its clip (D4.4 as amended).
        let layer = try XCTUnwrap((arriver.superview as? FlightClip)?.superview as? FlightLayer, "the arriver flies")
        let shown = arriver.convert(arriver.bounds, to: nil)
        XCTAssertEqual(shown.minY, 300, accuracy: 0.5, "halfway between 100 and 500")
        XCTAssertEqual(shown.width, 300, accuracy: 0.5, "halfway between 400 and 200")
        return layer
    }

    /// A route's content holds a document-plane sibling just above rank ½;
    /// the flight layer, at depth 0, drew under it and the flight was never
    /// seen. It is ranked above every sibling, as a transition snapshot is.
    func testTheFlightLayerIsAboveEveryRankedSibling() throws {
        let p = presenter()
        let plane = UIView(frame: window.bounds)
        let layer = try fly(p) { _ in
            self.window.addSubview(plane)
            plane.setPaintForeground(aboveAuthored: false)
        }
        XCTAssertTrue(layer.superview === window, "in the window, the presentation root here")
        let others = window.subviews.filter { $0 !== layer }
        XCTAssertFalse(others.isEmpty)
        for v in others {
            XCTAssertGreaterThan(layer.layer.zPosition, v.layer.zPosition, "above \(type(of: v))")
        }
    }

    /// A photo closing from an overlay over the routes (the leaver, in the
    /// window's presentation) into a thumbnail in a route (the arriver, in a
    /// controller's view inside it) flies in the outer presentation, over
    /// the overlay's fading backdrop, not under it in the route's.
    func testAFlightFromAnEnclosingPresentationFliesInIt() throws {
        let p = presenter()
        let route = UIViewController()
        let layer = try fly(p) { parent in
            route.view.frame = self.window.bounds
            self.window.insertSubview(route.view, belowSubview: p.viewport)
            route.view.addSubview(parent)
        }
        XCTAssertTrue(layer.superview === window, "the leaver's presentation encloses the arriver's: it flies there")
        XCTAssertFalse(route.view.subviews.contains { $0 is FlightLayer })
    }

    /// The other way, from a route into the window's overlay: B's own
    /// presentation is the outer one, unchanged (D4 step 3).
    func testAFlightIntoTheOuterPresentationFliesInIt() throws {
        let p = presenter()
        let route = UIViewController()
        route.view.frame = window.bounds
        window.insertSubview(route.view, belowSubview: p.viewport)
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "props": ["testId": "n1"]], ["op": "create", "id": 2, "kind": "view", "props": ["testId": "n2"]], ["op": "create", "id": 3, "kind": "view", "props": ["testId": "n3"]],
            ["op": "children", "id": 1, "ids": [2, 3]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 100.0, "w": 400.0, "h": 300.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0]]))
        let leaver = try XCTUnwrap(p.views[2])
        route.view.addSubview(leaver)
        p.apply(wireBatch([
            ["op": "flight", "id": 4, "from": 2], ["op": "destroy", "id": 2],
            ["op": "create", "id": 4, "kind": "view", "props": ["testId": "n4"]], ["op": "children", "id": 3, "ids": [4]],
            ["op": "frame", "id": 4, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
            ["op": "present", "id": 4, "property": "flight", "x": 0.25, "y": 0.0]]))
        RunLoop.main.run(until: Date().addingTimeInterval(0.05))
        let layer = try XCTUnwrap((p.views[4]?.superview as? FlightClip)?.superview as? FlightLayer)
        XCTAssertTrue(layer.superview === window)
    }
    private func png(_ root: URL, _ name: String, width: Int, height: Int) throws {
        let context = try XCTUnwrap(CGContext(data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: width * 4,
            space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        context.setFillColor(red: 0.9, green: 0.88, blue: 0.8, alpha: 1); context.fill(CGRect(x: 0, y: 0, width: width, height: height))
        let destination = try XCTUnwrap(CGImageDestinationCreateWithURL(root.appendingPathComponent(name) as CFURL, "public.png" as CFString, 1, nil))
        CGImageDestinationAddImage(destination, try XCTUnwrap(context.makeImage()), nil)
        XCTAssertTrue(CGImageDestinationFinalize(destination))
    }
    private func land(_ view: NodeView, _ source: String, _ loader: RasterLoader, _ resolver: AssetResolver) {
        view.loadGeneration += 1
        loader.load(view, source: source, resolver: resolver)
        let end = Date(timeIntervalSinceNow: 5)
        while view.raster == nil && Date() < end { RunLoop.main.run(mode: .default, before: Date(timeIntervalSinceNow: 0.01)) }
    }

    /// A new image node's raster lands a turn or more after the commit that
    /// starts its flight, and the leaver is hidden in that commit: on a
    /// device the photo vanished for a frame or two at the start of the
    /// flight (Signal Clone, build 20). Until its own lands, the arriver
    /// draws the leaver's decoded image, in the same transaction; then its
    /// own, at its own size; a flight that ends early lets the leaver's go.
    func testAnArriverDrawsTheLeaversImageUntilItsOwnLands() throws {
        let root = URL(fileURLWithPath: NSTemporaryDirectory()).appendingPathComponent("exact-flight-stand-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: false)
        defer { try? FileManager.default.removeItem(at: root) }
        try png(root, "thumb.png", width: 200, height: 150)
        try png(root, "full.png", width: 400, height: 100)
        let p = presenter(), loader = RasterLoader(), resolver = AssetResolver(root: root)
        defer { loader.shutdown(); withExtendedLifetime(resolver) {} }
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "props": ["testId": "n1"]],
            ["op": "create", "id": 2, "kind": "image", "props": ["testId": "n2"], "style": ["object_fit": "none", "object_position": [0.0, 0.0]]],
            ["op": "create", "id": 3, "kind": "view", "props": ["testId": "n3"]],
            ["op": "children", "id": 1, "ids": [2, 3]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 100.0, "w": 400.0, "h": 300.0],
            contentOp(2, 400, 300, padding: [20, 15, 20, 15]),
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0]]))
        let leaver = try XCTUnwrap(p.views[2])
        land(leaver, "thumb.png", loader, resolver)
        let thumb = try XCTUnwrap(leaver.raster?.image.image, "the leaver's image decoded")
        p.apply(wireBatch([
            ["op": "flight", "id": 4, "from": 2], ["op": "destroy", "id": 2],
            ["op": "create", "id": 4, "kind": "image", "props": ["testId": "n4"], "style": ["object_fit": "contain", "object_position": [0.0, 0.0]]],
            ["op": "children", "id": 3, "ids": [4]],
            ["op": "frame", "id": 4, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
            contentOp(4, 400, 800, padding: [30, 10, 30, 10]),
            ["op": "present", "id": 4, "property": "flight", "x": 0.0, "y": 0.0]]))
        let arriver = try XCTUnwrap(p.views[4])
        XCTAssertNil(arriver.raster, "no raster of its own yet (no session loads it here)")
        XCTAssertTrue(arriver.superview is FlightLayer, "it flies")
        let drawn = try XCTUnwrap(arriver.imageLayer, "it draws in the commit that hid the leaver")
        XCTAssertTrue((drawn.contents as AnyObject?) === thumb, "the leaver's pixels")
        XCTAssertEqual(drawn.frame, CGRect(x: 15, y: 20, width: 200, height: 150))
        p.apply(wireBatch([["op": "present", "id": 4, "property": "flight", "x": 0.5, "y": 0.0]]))
        XCTAssertTrue((arriver.imageLayer?.contents as AnyObject?) === thumb, "still the leaver's mid-flight")
        XCTAssertEqual(arriver.flightLook?.image, CGRect(x: 12.5, y: 25, width: 290, height: 217.5))
        land(arriver, "full.png", loader, resolver)
        let full = try XCTUnwrap(arriver.raster?.image.image)
        p.apply(wireBatch([["op": "present", "id": 4, "property": "flight", "x": 1.0, "y": 0.0]]))
        XCTAssertTrue(((arriver.imageLayer?.contents ?? arriver.imageLayer?.sublayers?.first?.contents) as AnyObject?) === full, "its own pixels once they land")
        XCTAssertNil(arriver.flightLook?.stand, "the leaver's lease let go")
        XCTAssertEqual(arriver.flightLook?.image, CGRect(x: 10, y: 30, width: 380, height: 95))
        p.landFlight(try XCTUnwrap(p.flights[4]))
        XCTAssertEqual(arriver.imageLayer?.frame, CGRect(x: 10, y: 30, width: 380, height: 95))
    }

    /// A flight whose arriver is destroyed mid-flight drops the look that
    /// holds the leaver's lease, even while something else keeps the view.
    func testAFlightThatEndsEarlyLetsTheLeaversImageGo() throws {
        let root = URL(fileURLWithPath: NSTemporaryDirectory()).appendingPathComponent("exact-flight-stand-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: false)
        defer { try? FileManager.default.removeItem(at: root) }
        try png(root, "thumb.png", width: 200, height: 150)
        let p = presenter(), loader = RasterLoader(), resolver = AssetResolver(root: root)
        defer { loader.shutdown(); withExtendedLifetime(resolver) {} }
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "props": ["testId": "n1"]],
            ["op": "create", "id": 2, "kind": "image", "props": ["testId": "n2"], "style": ["object_fit": "cover"]],
            ["op": "create", "id": 3, "kind": "view", "props": ["testId": "n3"]],
            ["op": "children", "id": 1, "ids": [2, 3]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 100.0, "w": 400.0, "h": 300.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0]]))
        land(try XCTUnwrap(p.views[2]), "thumb.png", loader, resolver)
        p.apply(wireBatch([
            ["op": "flight", "id": 4, "from": 2], ["op": "destroy", "id": 2],
            ["op": "create", "id": 4, "kind": "image", "props": ["testId": "n4"], "style": ["object_fit": "contain"]],
            ["op": "children", "id": 3, "ids": [4]],
            ["op": "frame", "id": 4, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
            ["op": "present", "id": 4, "property": "flight", "x": 0.3, "y": 0.0]]))
        let arriver = try XCTUnwrap(p.views[4])
        XCTAssertNotNil(arriver.flightLook?.stand, "drawing the leaver's image")
        p.apply(wireBatch([["op": "children", "id": 3, "ids": []], ["op": "destroy", "id": 4]]))
        XCTAssertNil(arriver.flightLook, "the look, and the lease in it, went with the flight")
    }

    func testZoomableScrollerKeepsZoomWhileItsOnlyChildFlies() throws {
        let p = presenter()
        defer { p.reset() }
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "props": ["testId": "root"]],
            ["op": "create", "id": 2, "kind": "view", "props": ["testId": "thumb"]],
            ["op": "create", "id": 3, "kind": "scroll",
             "props": ["testId": "scroller", "scrollZoom": "2"],
             "style": ["overflow_x": "auto", "overflow_y": "auto", "min_zoom": 1.0, "max_zoom": 4.0]],
            ["op": "create", "id": 4, "kind": "image", "props": ["testId": "photo"]],
            ["op": "children", "id": 3, "ids": [4]],
            ["op": "children", "id": 1, "ids": [2, 3]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 100.0, "h": 100.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 300.0, "h": 300.0],
            ["op": "content", "id": 3, "w": 200.0, "h": 200.0],
            ["op": "frame", "id": 4, "x": 0.0, "y": 0.0, "w": 200.0, "h": 200.0],
        ]))
        let scroller = try XCTUnwrap(p.views[3])
        let sv = try XCTUnwrap(scroller.scroll)
        let child = try XCTUnwrap(p.views[4])
        XCTAssertEqual(sv.zoomScale, 2, accuracy: 0.01)
        XCTAssertTrue(scroller.extras?.zoom?.child === child)

        // Start a flight on the scroller's only child, then trigger another batch so `settleZoom` runs mid-flight.
        p.apply(wireBatch([
            ["op": "flight", "id": 4, "from": 2],
            ["op": "present", "id": 4, "property": "flight", "x": 0.5, "y": 0.0],
        ]))
        XCTAssertTrue(p.isFlying(child))
        p.apply(wireBatch([
            ["op": "props", "id": 3, "set": ["scrollZoom": "2.5"]],
            ["op": "content", "id": 3, "w": 200.0, "h": 200.0],
        ]))
        XCTAssertNotNil(scroller.extras?.zoom, "flying the sole child must not drop zoom")
        XCTAssertEqual(sv.zoomScale, 2.5, accuracy: 0.01, "zoom scale stays active while the child flies")
        XCTAssertTrue(scroller.extras?.zoom?.child === child)
        XCTAssertEqual(child.transform, .identity, "zoom placement must not clobber a flying image's identity transform")

        // A second child alongside the flying child still drops zoom.
        p.apply(wireBatch([
            ["op": "create", "id": 5, "kind": "view", "props": ["testId": "extra"]],
            ["op": "children", "id": 3, "ids": [4, 5]],
            ["op": "frame", "id": 5, "x": 0.0, "y": 200.0, "w": 100.0, "h": 40.0],
        ]))
        XCTAssertNil(scroller.extras?.zoom, "a second child alongside a flying child drops zoom")
        XCTAssertEqual(sv.zoomScale, 1, accuracy: 0.01)

        // Removing the second child and landing applies zoom back onto the landed child.
        p.apply(wireBatch([
            ["op": "children", "id": 3, "ids": [4]],
            ["op": "destroy", "id": 5],
            ["op": "land", "id": 4],
            ["op": "props", "id": 3, "set": ["scrollZoom": "2"]],
        ]))
        XCTAssertFalse(p.isFlying(child))
        XCTAssertEqual(sv.zoomScale, 2, accuracy: 0.01)
        XCTAssertEqual(child.zoomFactor, 2, accuracy: 0.01)
    }

    func testOpacityPresentedWhileFlyingSurvivesShowAndLanding() throws {
        let p = presenter()
        defer { p.reset() }
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "props": ["testId": "root"]],
            ["op": "create", "id": 2, "kind": "view", "props": ["testId": "leaver"]],
            ["op": "create", "id": 3, "kind": "view", "props": ["testId": "arriver"]],
            ["op": "children", "id": 1, "ids": [2, 3]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 80.0, "h": 80.0],
            ["op": "frame", "id": 3, "x": 160.0, "y": 240.0, "w": 120.0, "h": 90.0],
        ]))
        let arriver = try XCTUnwrap(p.views[3])
        p.apply(wireBatch([
            ["op": "flight", "id": 3, "from": 2],
            ["op": "present", "id": 3, "property": "flight", "x": 0.3, "y": 0.0],
        ]))
        XCTAssertTrue(p.isFlying(arriver))
        p.apply(wireBatch([
            ["op": "present", "id": 3, "property": "opacity", "x": 0.45, "y": 0.0],
            ["op": "present", "id": 3, "property": "flight", "x": 0.7, "y": 0.0],
        ]))
        XCTAssertEqual(arriver.alpha, 0.45, accuracy: 0.01, "opacity presented mid-flight stays through showFlight")
        p.apply(wireBatch([["op": "land", "id": 3]]))
        XCTAssertFalse(p.isFlying(arriver))
        XCTAssertEqual(arriver.alpha, 0.45, accuracy: 0.01, "landing keeps opacity presented while flying")
    }

    func testExitingFlyingViewLandsPlacedAndKeepsGhostState() throws {
        let p = presenter()
        defer { p.reset() }
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "props": ["testId": "root"]],
            ["op": "create", "id": 2, "kind": "view", "props": ["testId": "leaver"]],
            ["op": "create", "id": 3, "kind": "view", "props": ["testId": "arriver"]],
            ["op": "children", "id": 1, "ids": [2, 3]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
            ["op": "frame", "id": 2, "x": 10.0, "y": 20.0, "w": 80.0, "h": 80.0],
            ["op": "frame", "id": 3, "x": 140.0, "y": 220.0, "w": 100.0, "h": 60.0],
        ]))
        let root = try XCTUnwrap(p.views[1]), arriver = try XCTUnwrap(p.views[3])
        p.apply(wireBatch([
            ["op": "flight", "id": 3, "from": 2],
            ["op": "present", "id": 3, "property": "flight", "x": 0.4, "y": 0.0],
        ]))
        XCTAssertTrue(p.isFlying(arriver))
        p.apply(wireBatch([
            ["op": "exit", "id": 3],
            ["op": "present", "id": 3, "property": "opacity", "x": 0.25, "y": 0.0],
        ]))
        XCTAssertNil(p.views[3], "exit retired the view from views")
        XCTAssertTrue(p.isLeaving(arriver))
        p.apply(wireBatch([["op": "land", "id": 3]]))
        XCTAssertFalse(p.isFlying(arriver))
        XCTAssertTrue(arriver.superview === root, "the exiting ghost returns to its parent")
        XCTAssertEqual(arriver.frame.minX, 140, accuracy: 0.5, "the ghost lands at its laid-out x")
        XCTAssertEqual(arriver.frame.minY, 220, accuracy: 0.5, "the ghost lands at its laid-out y")
        XCTAssertEqual(arriver.frame.width, 100, accuracy: 0.5)
        XCTAssertEqual(arriver.frame.height, 60, accuracy: 0.5)
        XCTAssertFalse(arriver.isUserInteractionEnabled, "landing does not restore touches to an exiting ghost")
        XCTAssertTrue(arriver.accessibilityElementsHidden, "landing does not unhide an exiting ghost from accessibility")
        XCTAssertEqual(arriver.alpha, 0.25, accuracy: 0.01, "landing keeps the exit's presented alpha")
    }
}
#endif
