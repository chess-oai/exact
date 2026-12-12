#if os(iOS)
import UIKit
import XCTest
@testable import ExactKit

/// A bordered scroller's scroll view sits at its padding box (expo/exact#1947): its bounds and one layer radius clip
/// the padding edge, with no mask on the scrolling layer, while its children, CSS's scroll metrics and its touches stay
/// as they were with the scroll view at the border box.
///   bun host/apple/build.mjs --test --ios --only ScrollPortIOSTests
final class ScrollPortIOSTests: XCTestCase {
    private var window: UIWindow?
    override func tearDown() {
        window?.isHidden = true
        window = nil
        super.tearDown()
    }

    /// A 120 point scroller at the window's (0, 0), blue, scrolling both axes, holding one red child at its padding
    /// edge, 104 wide and 300 tall.
    private func scroller(_ rows: [String: Any], frame: CGRect = CGRect(x: 0, y: 0, width: 120, height: 120),
                          in window: UIWindow? = nil) -> (Presenter, NodeView, NodeView, ScrollView) {
        let p = Presenter(), w = window ?? UIWindow(frame: CGRect(x: 0, y: 0, width: 200, height: 200))
        self.window = w
        p.viewport.frame = w.bounds; (w.rootViewController?.view ?? w).addSubview(p.viewport); w.makeKeyAndVisible()
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"], ["op": "create", "id": 2, "kind": "view"],
            ["op": "create", "id": 3, "kind": "view", "style": ["background_color": [255, 0, 0, 255]]],
            look(rows),
            ["op": "children", "id": 2, "ids": [3]], ["op": "children", "id": 1, "ids": [2]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": w.bounds.width, "h": w.bounds.height],
            ["op": "frame", "id": 2, "x": frame.minX, "y": frame.minY, "w": frame.width, "h": frame.height],
        ] + laid(rows)))
        // Its frame, port and clip settle with the batch, before any display
        return (p, p.views[2]!, p.views[3]!, p.views[2]!.scroll!)
    }

    private func look(_ rows: [String: Any]) -> [String: Any] {
        ["op": "style", "id": 2, "style": rows.merging(["overflow_x": "auto", "overflow_y": "auto", "background_color": [0, 0, 255, 255]]) { a, _ in a }]
    }

    /// What the kernel lays out for `rows`: the child at the padding edge, the content to its end and the bottom border.
    private func laid(_ rows: [String: Any], width: CGFloat = 120) -> [[String: Any]] {
        let all = rows["border_width"] as? Double ?? 0
        let top = rows["border_width_top"] as? Double ?? all, bottom = rows["border_width_bottom"] as? Double ?? all
        let left = rows["border_width_left"] as? Double ?? all, right = rows["border_width_right"] as? Double ?? all
        return [["op": "frame", "id": 3, "x": left, "y": top, "w": Double(width) - left - right, "h": 300],
                ["op": "content", "id": 2, "w": Double(width), "h": top + 300 + bottom]]
    }

    /// The scroller's pixels at 1x, 120 points square.
    private func shot(_ node: NodeView, _ child: NodeView) throws -> (Int, Int) -> [UInt8] {
        window?.layoutIfNeeded()
        node.layer.displayIfNeeded(); child.layer.displayIfNeeded()
        let context = try XCTUnwrap(CGContext(data: nil, width: 120, height: 120, bitsPerComponent: 8, bytesPerRow: 480,
            space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        context.translateBy(x: 0, y: 120); context.scaleBy(x: 1, y: -1)
        node.layer.render(in: context)
        let bytes = Array(UnsafeBufferPointer(start: try XCTUnwrap(context.data).assumingMemoryBound(to: UInt8.self), count: 120 * 480))
        return { x, y in Array(bytes[(y * 480 + x * 4)..<(y * 480 + x * 4 + 4)]) }
    }

    /// Half green over the blue ground, with none of the child's red.
    private func borderOverGround(_ ink: [UInt8], _ message: String, line: UInt = #line) {
        XCTAssertEqual(ink[0], 0, message, line: line)
        XCTAssertEqual(Double(ink[1]), 128, accuracy: 2, message, line: line)
        XCTAssertEqual(Double(ink[2]), 127, accuracy: 2, message, line: line)
    }

    /// The scroll view of an 8 point bordered scroller with radius 24 sits at the padding box, (8, 8, 104, 104), and
    /// clips with its bounds and the padding edge's radius, 16, with no mask; its square twin with its bounds alone.
    /// Either way a translucent border shows the box's ground and the child reaches the padding edge, scrolled or not.
    func testABorderedScrollerClipsWithItsOwnBoundsAndRadius() throws {
        let border: [String: Any] = ["border_radius": 24.0, "border_width": 8.0, "border_color_top": [0, 255, 0, 128]]
        let (p, node, child, scroll) = scroller(border)
        let red: [UInt8] = [255, 0, 0, 255], clear: [UInt8] = [0, 0, 0, 0]
        for offset: CGFloat in [0, 40] {
            scroll.contentOffset.y = offset
            let at = try shot(node, child)
            XCTAssertEqual(scroll.frame, CGRect(x: 8, y: 8, width: 104, height: 104), "the scroll view is at the padding box")
            XCTAssertNil(scroll.layer.mask, "no mask moves with the scrolling layer, scrolled by \(offset)")
            XCTAssertEqual(scroll.layer.cornerRadius, 16, "the padding edge's radius")
            XCTAssertEqual(scroll.layer.cornerCurve, .circular)
            XCTAssertTrue(scroll.clipsToBounds)
            XCTAssertEqual(at(60, 60), red)
            XCTAssertEqual(at(14, 14), red, "the child reaches the padding edge's curve, scrolled by \(offset)")
            borderOverGround(at(10, 10), "and stops there, scrolled by \(offset)")
            borderOverGround(at(60, 4), "and along its side, scrolled by \(offset)")
            XCTAssertEqual(at(3, 3), clear)
        }
        scroll.contentOffset.y = 0
        /// The scroll view's layer is the one rounded clip: the node that paints the border clips nothing.
        func oneClip(_ message: String, line: UInt = #line) {
            XCTAssertFalse(node.layer.masksToBounds, message, line: line)
            XCTAssertNil(node.layer.mask, message, line: line)
            XCTAssertNil(node.clipBox, message, line: line)
        }
        oneClip("both axes scroll")
        // One axis hidden, which clips the node's own layer at the border box.
        p.apply(wireBatch([look(border.merging(["overflow_x": "hidden"]) { _, b in b })]))
        _ = try shot(node, child)
        oneClip("one axis hidden")
        XCTAssertEqual(scroll.layer.cornerRadius, 16)
        XCTAssertNil(scroll.layer.mask)
        p.apply(wireBatch([look(border)]))

        p.apply(wireBatch([look(["border_width": 8.0, "border_color_top": [0, 255, 0, 128]])]))
        let at = try shot(node, child)
        XCTAssertEqual(scroll.frame, CGRect(x: 8, y: 8, width: 104, height: 104), "a square twin too")
        XCTAssertNil(scroll.layer.mask, "its bounds are the square padding edge")
        XCTAssertEqual(scroll.layer.cornerRadius, 0)
        borderOverGround(at(4, 60), "the border shows the ground")
        XCTAssertEqual(at(10, 60), red)
    }

    /// At the padding box the scroller's children stay where layout put them and CSS's metrics are the padding box's:
    /// at rest and at both ends, with a fractional border, and as the borders move and come and go at rest.
    func testABorderedScrollersContentKeepsItsPlaceAndMetrics() throws {
        let border: [String: Any] = ["border_width": 8.0]
        let (p, node, child, scroll) = scroller(border)
        let w = try XCTUnwrap(window)
        func check(_ offset: CGFloat, childY: CGFloat, client: CGFloat = 104, _ message: String, line: UInt = #line) {
            w.layoutIfNeeded()
            let metrics = node.scrollMetricsValues()
            XCTAssertEqual(metrics[1], Double(offset), accuracy: 0.01, "scrollTop, \(message)", line: line)
            XCTAssertEqual(metrics[3], Double(client + 196), accuracy: 0.01, "scrollHeight, \(message)", line: line)
            XCTAssertEqual(metrics[5], Double(client), accuracy: 0.01, "clientHeight, \(message)", line: line)
            XCTAssertEqual(child.convert(child.bounds, to: w).minY, childY - offset, accuracy: 0.01, "the child's place, \(message)", line: line)
            XCTAssertEqual(child.convert(child.bounds, to: w).minX, 8, accuracy: 0.01, "the child's left, \(message)", line: line)
        }
        for offset: CGFloat in [0, 9, 33, 40, 196] {
            scroll.contentOffset.y = offset
            check(offset, childY: 8, "at \(offset)")
        }
        XCTAssertEqual(scroll.contentSize.height + scroll.adjustedContentInset.top + scroll.adjustedContentInset.bottom - scroll.bounds.height, 196,
                       accuracy: 0.01, "the range is the content's past the padding box")

        // The top border grows to 16 and the bottom one goes: the range stays. Away from the start the child, which
        // layout moves down by 8, is the scroll anchor and keeps its place on screen, so scrollTop moves by as much
        // (`ScrollAnchoringIOS.swift`), as with the scroll view at the border box.
        let moved: [String: Any] = ["border_width": 8.0, "border_width_top": 16.0, "border_width_bottom": 0.0]
        for offset: CGFloat in [40, 188] {
            p.apply(wireBatch([look(border)] + laid(border)))
            scroll.contentOffset.y = offset
            w.layoutIfNeeded()
            p.apply(wireBatch([look(moved)] + laid(moved)))
            check(offset + 8, childY: 16, "top 16 and bottom 0, from \(offset)")
            XCTAssertEqual(scroll.frame, CGRect(x: 8, y: 16, width: 104, height: 104))
        }
        // The border goes and comes back at rest, the child keeping its place on screen.
        p.apply(wireBatch([look(border)] + laid(border)))
        scroll.contentOffset.y = 40
        let none: [String: Any] = ["border_width": 0.0]
        p.apply(wireBatch([look(none)] + laid(none)))
        w.layoutIfNeeded()
        XCTAssertEqual(node.scrollMetricsValues()[1], 32, accuracy: 0.01, "no border: the anchor keeps the child's place")
        XCTAssertEqual(child.convert(child.bounds, to: w).minY, -32, accuracy: 0.01)
        XCTAssertEqual(scroll.frame, CGRect(x: 0, y: 0, width: 120, height: 120), "and the scroll view is at the border box")
        p.apply(wireBatch([look(border)] + laid(border)))
        check(40, childY: 8, "the border back")

        // A fractional border clips on the device's pixel grid, and the port is what it leaves.
        let thin: [String: Any] = ["border_width": 1.2]
        scroll.contentOffset.y = 0
        p.apply(wireBatch([look(thin), ["op": "frame", "id": 3, "x": 1.2, "y": 1.2, "w": 117.6, "h": 300], ["op": "content", "id": 2, "w": 120, "h": 302.4]]))
        let b = node.devicePixels(1.2)
        w.layoutIfNeeded()
        XCTAssertEqual(scroll.frame, CGRect(x: b, y: b, width: 120 - 2 * b, height: 120 - 2 * b))
        XCTAssertEqual(node.scrollMetricsValues()[4], Double(120 - 2 * b), accuracy: 0.01, "clientWidth is the native port's")
        XCTAssertEqual(child.convert(child.bounds, to: w).minY, 1.2, accuracy: 1 / w.screen.scale + 0.01, "the child stays where layout put it, on the pixel grid")
    }

    /// The border strip outside the scroll view is still the scroll view's, at its place among the node's subviews; a
    /// child takes only touches inside the padding edge, its corners' curves included.
    func testABorderedScrollersBorderTakesItsTouches() throws {
        let (p, node, child, scroll) = scroller(["border_radius": 24.0, "border_width": 8.0])
        // The child as large as the box, under the border, as a row's hit slop may lie
        p.apply(wireBatch([["op": "frame", "id": 3, "x": 0, "y": 0, "w": 120, "h": 300]]))
        window?.layoutIfNeeded()
        for offset: CGFloat in [0, 40] {
            scroll.contentOffset.y = offset
            XCTAssertTrue(node.hitTest(CGPoint(x: 60, y: 4), with: nil) === scroll, "4 points into the border, scrolled by \(offset)")
            XCTAssertTrue(node.hitTest(CGPoint(x: 4, y: 60), with: nil) === scroll, "the left border, scrolled by \(offset)")
            XCTAssertTrue(node.hitTest(CGPoint(x: 10, y: 10), with: nil) === scroll, "between the inner curve and the inner rect, scrolled by \(offset)")
            XCTAssertTrue(node.hitTest(CGPoint(x: 60, y: 60), with: nil) === child, "inside the padding edge, scrolled by \(offset)")
            XCTAssertTrue(node.hitTest(CGPoint(x: 14, y: 14), with: nil) === child, "inside its curve, scrolled by \(offset)")
            XCTAssertNil(node.hitTest(CGPoint(x: 60, y: 121), with: nil), "outside the box")
        }
        scroll.contentOffset.y = 0

        // `pointer-events: none` on the scroller: an `auto` child is a target only inside the padding edge.
        p.apply(wireBatch([look(["border_radius": 24.0, "border_width": 8.0, "pointer_events": "none"]),
                           ["op": "style", "id": 3, "style": ["background_color": [255, 0, 0, 255], "pointer_events": "auto"]]]))
        XCTAssertNil(node.hitTest(CGPoint(x: 60, y: 4), with: nil), "under the border, nothing")
        XCTAssertTrue(node.hitTest(CGPoint(x: 60, y: 60), with: nil) === child)

        // An empty bordered scroller is its owner's under the border, as inside it.
        p.apply(wireBatch([look(["border_radius": 24.0, "border_width": 8.0]), ["op": "children", "id": 2, "ids": []],
                           ["op": "content", "id": 2, "w": 120, "h": 120]]))
        window?.layoutIfNeeded()
        XCTAssertTrue(node.hitTest(CGPoint(x: 60, y: 4), with: nil) === node, "the border of an empty scroller is its node's")
        XCTAssertTrue(node.hitTest(CGPoint(x: 60, y: 60), with: nil) === node, "as its inside is")
    }

    /// A scroller drawn past its box, a default glass surface and a windowed list keep the scroll view at the border
    /// box, with the padding edge as a mask where there is one.
    func testAReachedOrGlassScrollerKeepsItsScrollViewAtTheBorderBox() throws {
        guard UIApplication.shared.connectedScenes.first is UIWindowScene else { throw missing("scene", "glass draws in a scene's window") }
        let rows: [String: Any] = ["border_radius": 24.0, "border_width": 8.0]
        let (p, node, _, scroll) = scroller(rows)
        XCTAssertEqual(scroll.frame, CGRect(x: 8, y: 8, width: 104, height: 104))
        scroll.contentOffset.y = 40
        node.setReach(UIEdgeInsets(top: 20, left: 0, bottom: 0, right: 0))
        XCTAssertEqual(scroll.frame, node.laidOutBox.inset(by: UIEdgeInsets(top: -20, left: 0, bottom: 0, right: 0)), "reach on one side: the border box outset")
        XCTAssertEqual(scroll.portInset, .zero)
        XCTAssertEqual(node.scrollMetricsValues()[1], 40, accuracy: 0.01, "and scrollTop is kept")
        node.setReach(.zero)
        XCTAssertEqual(scroll.frame, CGRect(x: 8, y: 8, width: 104, height: 104), "and back at the padding box")
        XCTAssertEqual(node.scrollMetricsValues()[1], 40, accuracy: 0.01)

        p.apply(wireBatch([["op": "props", "id": 2, "set": ["defaultSurface": "true", "popover": "auto", "defaultSurfaceRadius": "16"]]]))
        p.apply(wireBatch([look(rows)]))
        node.isHidden = false
        window?.layoutIfNeeded()
        XCTAssertNotNil(node.materialView, "a default glass surface")
        XCTAssertEqual(scroll.frame, CGRect(x: 0, y: 0, width: 120, height: 120), "keeps the border box")
        p.apply(wireBatch([["op": "props", "id": 2, "set": ["defaultSurface": "false"]], look(rows)]))
        XCTAssertNil(node.materialView)
        XCTAssertEqual(scroll.frame, CGRect(x: 8, y: 8, width: 104, height: 104))

        // Uneven corners keep the padding edge's mask, at the padding box.
        p.apply(wireBatch([look(["border_radius_top_left": 28.0, "border_radius_top_right": 8.0, "border_width": 6.0])]))
        XCTAssertEqual(scroll.frame, CGRect(x: 6, y: 6, width: 108, height: 108))
        XCTAssertNotNil(scroll.layer.mask, "corners that differ need a path")
        XCTAssertEqual(scroll.layer.cornerRadius, 0)
    }

    /// A zoomed bordered scroller ends its range with the child's zoomed edge at the padding edge.
    func testAZoomedBorderedScrollerEndsAtItsPaddingEdge() throws {
        let (p, node, child, scroll) = scroller(["border_width": 8.0, "min_zoom": 1, "max_zoom": 4])
        p.apply(wireBatch([["op": "props", "id": 2, "set": ["scrollZoom": "2"]]]))
        let w = try XCTUnwrap(window)
        w.layoutIfNeeded()
        XCTAssertEqual(scroll.zoomScale, 2)
        scroll.contentOffset = CGPoint(x: scroll.contentSize.width - scroll.bounds.width, y: 0)
        w.layoutIfNeeded()
        XCTAssertEqual(child.convert(child.bounds, to: w).maxX, 112, accuracy: 0.5, "the zoomed child's right edge at the padding edge")
        scroll.contentOffset = .zero
        w.layoutIfNeeded()
        XCTAssertEqual(child.convert(child.bounds, to: w).minX, 8, accuracy: 0.5, "and its left one at the start")
        _ = node
    }

    /// UIKit gives the scroll view the safe area its own frame lies in: a band less the border it lies under.
    func testABorderedScrollersSafeAreaLosesItsBorder() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "the screen's band reaches a scene's window") }
        let w = UIWindow(windowScene: scene), root = UIViewController()
        w.frame = scene.coordinateSpace.bounds; w.rootViewController = root
        w.makeKeyAndVisible()
        let band = w.safeAreaInsets.top
        try XCTSkipIf(band < 20, "the screen has a top band")
        for depth: CGFloat in [0, 3, 6, 10] {
            let (p, node, _, scroll) = scroller(["border_width": 6.0], frame: CGRect(x: 20, y: band - depth, width: 120, height: 120), in: w)
            p.viewport.contentInsetAdjustmentBehavior = .never
            w.layoutIfNeeded()
            XCTAssertEqual(node.convert(CGPoint.zero, to: w).y, band - depth, accuracy: 0.01, "the box is \(depth) points into the band")
            XCTAssertEqual(scroll.safeAreaInsets.top, max(0, depth - 6), accuracy: 0.01, "\(depth) points into the band")
            XCTAssertEqual(scroll.frame.minY, 6)
            p.viewport.removeFromSuperview()
        }
    }

    /// A drag that starts on the border pans the scroller, as one on its content does (touch runner).
    func testADragFromTheBorderPansTheScroller() throws {
        guard ProcessInfo.processInfo.environment["EXACT_TOUCH_PORT"] != nil else {
            throw missing("touch", "a real drag must start on a bordered scroller's border")
        }
        let scene = try XCTUnwrap(UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first)
        let w = UIWindow(windowScene: scene), root = UIViewController()
        w.frame = scene.coordinateSpace.bounds; w.rootViewController = root
        w.makeKeyAndVisible()
        let (_, node, _, scroll) = scroller(["border_width": 8.0], frame: CGRect(x: 40, y: 200, width: 120, height: 120), in: w)
        w.layoutIfNeeded()
        let touch = try TouchRunner(self)
        touch.waitForWindow(w)
        let start = node.convert(CGPoint(x: 60, y: 116), to: w), end = node.convert(CGPoint(x: 60, y: 16), to: w)
        XCTAssertTrue(w.hitTest(start, with: nil) === scroll, "4 points into the bottom border is the scroll view's")
        var request = try TouchRunner.aim(start, in: w)
        let to = try TouchRunner.aim(end, in: w)
        request.merge(["op": "drag", "to": to["point"]!, "screenTo": to["screen"]!, "press": 0.0, "hold": 0.1, "velocity": 250]) { _, new in new }
        XCTAssertEqual(try touch.ask(request)["done"] as? Bool, true)
        waitFor("the drag from the border scrolled", cap: 5) { scroll.contentOffset.y > 50 && !scroll.isTracking && !scroll.isDecelerating }
        XCTAssertGreaterThan(scroll.contentOffset.y, 50, "the scroll view tracked the finger from the border")
    }

    /// D14's keyboard and reservation depths count from the box's border edge: against a scroll view at the padding
    /// box they lose the border, so its port ends at the keyboard's top and starts at the reservation's edge, as at the
    /// border box.
    func testD14DepthsLoseTheBorderAtThePaddingBox() throws {
        let (_, node, _, scroll) = scroller(["border_width": 8.0])
        let w = try XCTUnwrap(window)
        var rows = ScrollInsetsIOS.Rows()
        rows.adjustment = .never
        func port() -> CGRect { scroll.convert(scroll.bounds.inset(by: scroll.adjustedContentInset), to: node) }
        XCTAssertTrue(ScrollInsetsIOS.write(scroll, in: w, terms: ScrollTerms(keyboard: [0, 0, 30, 0], bandReaches: [false, false, false, false]), rows: rows))
        XCTAssertEqual(port().maxY, 90, accuracy: 0.1, "the port ends at the keyboard's top, 30 points above the box's bottom")
        XCTAssertTrue(ScrollInsetsIOS.write(scroll, in: w, terms: ScrollTerms(reserved: [40, nil, nil, nil], bandReaches: [false, false, false, false]), rows: rows))
        XCTAssertEqual(port().minY, 40, accuracy: 0.1, "and starts where a 40 point reservation from the box's top ends")
        XCTAssertTrue(ScrollInsetsIOS.write(scroll, in: w, terms: ScrollTerms(keyboard: [0, 0, 5, 0], bandReaches: [false, false, false, false]), rows: rows))
        XCTAssertEqual(scroll.adjustedContentInset.bottom, 0, accuracy: 0.1, "a keyboard over the border alone covers none of the port")
    }

    /// A scroller whose node draws its own content, a button's, keeps its scroll view at the border box, where its
    /// node's clip still applies: the padding box is only for a scroll view that holds all its node clips.
    func testAnOwnPaintScrollerKeepsTheBorderBox() throws {
        let p = Presenter(), w = UIWindow(frame: CGRect(x: 0, y: 0, width: 200, height: 200))
        window = w
        p.viewport.frame = w.bounds; w.addSubview(p.viewport); w.makeKeyAndVisible()
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "button", "style": ["overflow_x": "auto", "overflow_y": "auto", "border_width": 8.0, "border_radius": 24.0]],
            ["op": "children", "id": 1, "ids": [2]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 200, "h": 200], ["op": "frame", "id": 2, "x": 0, "y": 0, "w": 120, "h": 120],
            ["op": "content", "id": 2, "w": 120, "h": 316],
        ]))
        let node = try XCTUnwrap(p.views[2]), scroll = try XCTUnwrap(node.scroll)
        XCTAssertEqual(scroll.portInset, .zero)
        XCTAssertEqual(scroll.frame, CGRect(x: 0, y: 0, width: 120, height: 120))
    }

    /// A frame alone that shrinks a heavily rounded scroller settles its port and its clip with the batch: a touch reads
    /// the new radius before anything displays.
    func testAFrameAloneSettlesThePortAndItsRadius() throws {
        let (p, node, child, scroll) = scroller(["border_width": 8.0, "border_radius": 100.0])
        let point = CGPoint(x: 18, y: 18)
        XCTAssertFalse(node.hitTest(point, with: nil) === child, "outside the 52 point inner radius")
        p.apply(wireBatch([["op": "frame", "id": 2, "x": 0, "y": 0, "w": 60, "h": 60]]))
        XCTAssertEqual(scroll.frame, CGRect(x: 8, y: 8, width: 44, height: 44))
        XCTAssertEqual(scroll.layer.cornerRadius, 22, "the reduced padding edge's radius")
        XCTAssertTrue(node.hitTest(point, with: nil) === child, "inside the new 22 point inner radius as the frame lands")
    }

    /// A layout transition's mask stays over the box as a border change moves the scroll view's padding origin.
    func testALayoutTransitionsMaskFollowsAMovedPaddingOrigin() throws {
        let (p, node, _, scroll) = scroller(["border_width": 8.0, "border_radius": 24.0])
        node.layoutResize = CGSize(width: 0, height: 20); node.applyTransform(); node.applySurface()
        let mask = try XCTUnwrap(scroll.layer.mask)
        let moved: [String: Any] = ["border_width": 8.0, "border_width_top": 16.0, "border_radius": 24.0]
        p.apply(wireBatch([look(moved)] + laid(moved)))
        XCTAssertEqual(scroll.frame.minY, 16)
        XCTAssertTrue(scroll.layer.mask === mask)
        XCTAssertEqual(mask.frame.origin, CGPoint(x: scroll.bounds.minX - scroll.frame.minX, y: scroll.bounds.minY - scroll.frame.minY),
                       "the mask is over the box")
        node.layoutResize = .zero; node.applyTransform(); node.applySurface()
    }

    /// A windowed list keeps its scroll view at the border box while it has a snapshot, and goes to the padding box once
    /// the snapshot is withdrawn, with its clip, in the same batch each way.
    func testASnapshotMovesTheScrollViewBothWays() throws {
        let (p, node, _, scroll) = scroller(["border_width": 8.0, "border_radius": 24.0])
        XCTAssertEqual(scroll.frame.minX, 8)
        p.apply(wireBatch([["op": "collections", "items": [["view": 2, "revision": 1, "scrollSequence": 0, "count": 20,
            "totalExtent": 300, "rows": [["view": 3, "root": 3, "epoch": 1]], "correction": NSNull()]]]]))
        XCTAssertTrue(p.collections.owns(2))
        XCTAssertEqual(scroll.frame, CGRect(x: 0, y: 0, width: 120, height: 120), "a snapshot: the border box")
        XCTAssertNotNil(scroll.layer.mask, "with the padding edge's mask")
        XCTAssertEqual(scroll.portInset, .zero)
        p.apply(wireBatch([["op": "collections", "items": [Any]()]]))
        XCTAssertFalse(p.collections.owns(2))
        XCTAssertEqual(scroll.frame, CGRect(x: 8, y: 8, width: 104, height: 104), "withdrawn: the padding box")
        XCTAssertNil(scroll.layer.mask)
        XCTAssertEqual(scroll.layer.cornerRadius, 16)
        XCTAssertEqual(scroll.paddingInset, .zero, "and no indicator floor")
        XCTAssertEqual(node.scrollFrame, scroll.frame)
    }

    /// Removing a border at the end of the range keeps the range valid between the frame's and the content's writes:
    /// no scroll event reports UIKit clamping the offset on the way.
    func testRemovingABorderAtTheEndReportsNoClamp() throws {
        let (p, _, _, scroll) = scroller(["border_width": 8.0])
        scroll.contentOffset.y = 196
        window?.layoutIfNeeded()
        var reported: [Double] = []
        p.onScrolled = { id, _, y in if id == 2 { reported.append(y) } }
        defer { p.onScrolled = nil }
        p.apply(wireBatch([look([:])]))
        XCTAssertEqual(scroll.contentOffset.y, 196, accuracy: 0.1)
        XCTAssertFalse(reported.contains { $0 < 195.9 }, "reported \(reported)")
    }

    /// A border change while the refresh control holds its room keeps the room and the content where they are.
    func testABorderChangeDuringARefreshKeepsItsRoom() throws {
        let (p, node, child, scroll) = scroller(["border_width": 8.0])
        let w = try XCTUnwrap(window)
        node.handlers.insert("refresh"); node.updateRefresh()
        let control = try XCTUnwrap(scroll.refreshControl)
        control.beginRefreshing()
        w.layoutIfNeeded()
        let room = scroll.adjustedContentInset.top, place = child.convert(child.bounds, to: w).minY
        XCTAssertGreaterThan(room, 0)
        p.apply(wireBatch([look([:])] + laid([:])))
        w.layoutIfNeeded()
        XCTAssertTrue(control.isRefreshing)
        XCTAssertEqual(scroll.adjustedContentInset.top, room, accuracy: 0.5, "the room is kept")
        XCTAssertEqual(child.convert(child.bounds, to: w).minY, place, accuracy: 0.5, "the child stays where it showed")
        control.endRefreshing()
    }

    /// A fling goes on through a border change that keeps the range, the content keeping its place on screen across
    /// it and no scroll event reporting a clamp (touch runner).
    func testAFlingGoesOnThroughABorderChange() throws {
        guard ProcessInfo.processInfo.environment["EXACT_TOUCH_PORT"] != nil else {
            throw missing("touch", "a real fling must run while the border changes")
        }
        let scene = try XCTUnwrap(UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first)
        let w = UIWindow(windowScene: scene), root = UIViewController()
        w.frame = scene.coordinateSpace.bounds; w.rootViewController = root
        w.makeKeyAndVisible()
        let (p, node, child, scroll) = scroller(["border_width": 8.0], frame: CGRect(x: 40, y: 200, width: 120, height: 120), in: w)
        // 900 points of content, a range of 796; without its border the child is 16 points taller, and the range the same
        p.apply(wireBatch([["op": "frame", "id": 3, "x": 8, "y": 8, "w": 104, "h": 900], ["op": "content", "id": 2, "w": 120, "h": 916]]))
        w.layoutIfNeeded()
        let touch = try TouchRunner(self)
        touch.waitForWindow(w)
        var request = try TouchRunner.aim(node.convert(CGPoint(x: 60, y: 110), to: w), in: w)
        let to = try TouchRunner.aim(node.convert(CGPoint(x: 60, y: 40), to: w), in: w)
        request.merge(["op": "drag", "to": to["point"]!, "screenTo": to["screen"]!, "press": 0.0, "hold": 0.0, "velocity": 700]) { _, new in new }
        XCTAssertEqual(try touch.ask(request)["done"] as? Bool, true)
        waitFor("the fling decelerates", cap: 3) { scroll.isDecelerating }
        let before = child.convert(child.bounds, to: w).minY, offset = scroll.contentOffset.y
        XCTAssertLessThan(offset, 700, "mid-range")
        var reported: [Double] = []
        p.onScrolled = { id, _, y in if id == 2 { reported.append(y) } }
        defer { p.onScrolled = nil }
        p.apply(wireBatch([look(["border_width": 0.0]), ["op": "frame", "id": 3, "x": 0, "y": 0, "w": 120, "h": 916],
                           ["op": "content", "id": 2, "w": 120, "h": 916]]))
        XCTAssertEqual(child.convert(child.bounds, to: w).minY, before, accuracy: 0.5, "the content keeps its place across the change")
        // The top border gone, keeping the content's place moves scrollTop up by its 8 points, and by nothing else
        XCTAssertFalse(reported.contains { abs($0 - Double(offset - 8)) > 1 }, "no clamp is reported: \(reported) from \(offset)")
        XCTAssertTrue(scroll.isDecelerating, "and the fling goes on")
        waitFor("the fling ends", cap: 5) { !scroll.isDecelerating && !scroll.isDragging }
        XCTAssertGreaterThan(scroll.contentOffset.y, offset)
    }

    /// UIKit gives each bordered scroller the band its own frame lies in, on every side: a 40 point band less the border
    /// it lies under, its children their place against the content's edges.
    func testTheBandOnEverySideLosesTheBorder() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "the screen's band reaches a scene's window") }
        let w = UIWindow(windowScene: scene), root = UIViewController()
        w.frame = scene.coordinateSpace.bounds; w.rootViewController = root
        w.makeKeyAndVisible()
        let device = w.safeAreaInsets
        root.additionalSafeAreaInsets = UIEdgeInsets(top: max(0, 40 - device.top), left: max(0, 40 - device.left),
                                                     bottom: max(0, 40 - device.bottom), right: max(0, 40 - device.right))
        w.layoutIfNeeded()
        let band = root.view.safeAreaInsets, size = root.view.bounds.size
        for depth: CGFloat in [0, 3, 6, 10] {
            let boxes: [(String, CGRect)] = [
                ("top", CGRect(x: 100, y: band.top - depth, width: 120, height: 120)),
                ("left", CGRect(x: band.left - depth, y: 300, width: 120, height: 120)),
                ("bottom", CGRect(x: 100, y: size.height - band.bottom + depth - 120, width: 120, height: 120)),
                ("right", CGRect(x: size.width - band.right + depth - 120, y: 300, width: 120, height: 120)),
            ]
            for (side, box) in boxes {
                let (p, node, child, scroll) = scroller(["border_width": 6.0], frame: box, in: w)
                p.viewport.contentInsetAdjustmentBehavior = .never
                w.layoutIfNeeded()
                XCTAssertEqual(scroll.frame, CGRect(x: 6, y: 6, width: 108, height: 108))
                let expected = max(0, depth - 6), safe = scroll.safeAreaInsets
                let got = side == "top" ? safe.top : side == "left" ? safe.left : side == "bottom" ? safe.bottom : safe.right
                XCTAssertEqual(got, expected, accuracy: 0.01, "\(side), \(depth) points into its 40 point band: \(safe)")
                if side == "top" {
                    XCTAssertEqual(child.safeAreaInsets.top, expected, accuracy: 0.01, "the child at the content's top")
                    XCTAssertEqual(child.safeAreaInsets.bottom, 0, accuracy: 0.01, "and its bottom, far below the port, in no band")
                }
                _ = node
                p.viewport.removeFromSuperview()
            }
        }
    }

    /// A tap on the border strip is the scroll view's, as with the scroll view under the border, and a fling that
    /// starts there moves the scroller on (touch runner).
    func testATapAndAFlingOnTheBorderAreTheScrollViews() throws {
        guard ProcessInfo.processInfo.environment["EXACT_TOUCH_PORT"] != nil else {
            throw missing("touch", "a real tap and fling must land on a bordered scroller's border")
        }
        let scene = try XCTUnwrap(UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first)
        let w = UIWindow(windowScene: scene), root = UIViewController()
        w.frame = scene.coordinateSpace.bounds; w.rootViewController = root
        w.makeKeyAndVisible()
        let (_, node, _, scroll) = scroller(["border_width": 8.0], frame: CGRect(x: 40, y: 200, width: 120, height: 120), in: w)
        w.layoutIfNeeded()
        final class Taps: NSObject { var count = 0; @objc func tapped() { count += 1 } }
        let taps = Taps(), tap = UITapGestureRecognizer(target: taps, action: #selector(Taps.tapped))
        scroll.addGestureRecognizer(tap)
        defer { scroll.removeGestureRecognizer(tap) }
        let touch = try TouchRunner(self)
        touch.waitForWindow(w)
        let strip = node.convert(CGPoint(x: 60, y: 4), to: w)
        _ = try touch.ask(try TouchRunner.aim(strip, in: w).merging(["op": "tap"]) { _, new in new })
        waitFor("the tap on the border reaches the scroll view", cap: 3) { taps.count == 1 }
        var request = try TouchRunner.aim(node.convert(CGPoint(x: 60, y: 116), to: w), in: w)
        let to = try TouchRunner.aim(node.convert(CGPoint(x: 60, y: 40), to: w), in: w)
        request.merge(["op": "drag", "to": to["point"]!, "screenTo": to["screen"]!, "press": 0.0, "hold": 0.0, "velocity": 1200]) { _, new in new }
        XCTAssertEqual(try touch.ask(request)["done"] as? Bool, true)
        waitFor("the fling from the border decelerates", cap: 3) { scroll.isDecelerating || scroll.contentOffset.y > 80 }
        waitFor("and ends", cap: 5) { !scroll.isDecelerating && !scroll.isDragging }
        XCTAssertGreaterThan(scroll.contentOffset.y, 80, "the fling carried past the finger's travel")
    }

    /// A pull on a bordered scroller refreshes, its spinner showing inside the padding box below the border (touch
    /// runner). With no app to hold it, the control's refresh ends at once: its place is read as the refresh fires.
    func testAPullOnABorderedScrollerShowsItsSpinnerInsideTheBorder() throws {
        guard ProcessInfo.processInfo.environment["EXACT_TOUCH_PORT"] != nil else {
            throw missing("touch", "a real pull must refresh a bordered scroller")
        }
        let scene = try XCTUnwrap(UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first)
        let w = UIWindow(windowScene: scene), root = UIViewController()
        w.frame = scene.coordinateSpace.bounds; w.rootViewController = root
        w.makeKeyAndVisible()
        let (p, node, _, scroll) = scroller(["border_width": 8.0], frame: CGRect(x: 40, y: 200, width: 240, height: 300), in: w)
        node.handlers.insert("refresh"); node.updateRefresh()
        let control = try XCTUnwrap(scroll.refreshControl)
        var spinner: CGRect?
        p.onRefresh = { if $0 == 2 { spinner = scroll.convert(control.frame, to: node).intersection(scroll.frame) } }
        defer { p.onRefresh = nil; control.endRefreshing() }
        w.layoutIfNeeded()
        let touch = try TouchRunner(self)
        touch.waitForWindow(w)
        var request = try TouchRunner.aim(node.convert(CGPoint(x: 120, y: 40), to: w), in: w)
        let to = try TouchRunner.aim(node.convert(CGPoint(x: 120, y: 290), to: w), in: w)
        request.merge(["op": "drag", "to": to["point"]!, "screenTo": to["screen"]!, "press": 0.0, "hold": 0.3, "velocity": 300]) { _, new in new }
        XCTAssertEqual(try touch.ask(request)["done"] as? Bool, true)
        waitFor("the pull refreshes", cap: 5) { spinner != nil }
        let shown = try XCTUnwrap(spinner)
        XCTAssertFalse(shown.isEmpty, "the spinner shows in the scroll view")
        XCTAssertGreaterThanOrEqual(shown.minY, 8, "below the border: \(shown)")
        XCTAssertGreaterThanOrEqual(shown.minX, 8); XCTAssertLessThanOrEqual(shown.maxX, 232, "and inside the side borders")
    }

    /// A scroller with D14's terms, its border box at (0, 60) and 300 by 240, 600 points of content, in a controller's
    /// view whose band is `band` on top.
    private func termsScroller(band: CGFloat = 0, border: Double) -> (Presenter, NodeView, NodeView, ScrollView, UIView) {
        let w = UIWindow(frame: CGRect(x: 0, y: 0, width: 300, height: 400)), host = UIViewController()
        w.rootViewController = host; w.makeKeyAndVisible(); window = w
        if band > 0 { host.view.ordinaryBand = UIEdgeInsets(top: band, left: 0, bottom: 0, right: 0) }
        let p = Presenter()
        host.view.addSubview(p.viewport); p.viewport.frame = host.view.bounds
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "style": ["overflow_y": "scroll", "border_width": border]],
            ["op": "create", "id": 2, "kind": "view", "style": ["background_color": [255, 0, 0, 255]]],
            ["op": "children", "id": 1, "ids": [2]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 60.0, "w": 300.0, "h": 240.0],
            ["op": "frame", "id": 2, "x": border, "y": border, "w": 300 - 2 * border, "h": 600.0],
            ["op": "content", "id": 1, "w": 300.0, "h": 600 + 2 * border],
            terms(),
        ]))
        w.layoutIfNeeded()
        return (p, p.views[1]!, p.views[2]!, p.views[1]!.scroll!, host.view)
    }

    private func terms() -> [String: Any] {
        ["op": "scrollTerms", "id": 1, "scrollTerms": ["reach": [0.0, 0.0, 0.0, 0.0], "reserved": [NSNull(), NSNull(), NSNull(), NSNull()],
                                                       "keyboard": [0.0, 0.0, 0.0, 0.0], "bandReaches": [true, true, true, true],
                                                       "container": [true, true, true, true]]]
    }

    /// A scroller moving under an animated scroll loses its border in a batch whose frame and terms come before its
    /// style: the writers place its frame with the port it has, and the port moves with the frame once, so the content
    /// keeps its place on screen. Either order.
    func testAMovingScrollerKeepsItsContentAcrossABorderChange() throws {
        for styleFirst in [false, true] {
            let (p, _, child, scroll, view) = termsScroller(border: 8)
            scroll.contentOffset.y = 100
            view.layoutIfNeeded()
            let place = child.convert(child.bounds, to: view).minY
            scroll.setContentOffset(CGPoint(x: 0, y: 300), animated: true)
            let frame: [String: Any] = ["op": "frame", "id": 1, "x": 0.0, "y": 60.0, "w": 300.0, "h": 240.0]
            let style: [String: Any] = ["op": "style", "id": 1, "style": ["overflow_y": "scroll", "border_width": 0.0]]
            p.apply(wireBatch(styleFirst ? [style, frame, terms()] : [frame, terms(), style]))
            XCTAssertEqual(scroll.frame, CGRect(x: 0, y: 0, width: 300, height: 240), "style first: \(styleFirst)")
            XCTAssertEqual(scroll.contentOffset.y, 100, accuracy: 0.5, "the offset is where it was, style first: \(styleFirst)")
            XCTAssertEqual(child.convert(child.bounds, to: view).minY, place, accuracy: 0.5, "and the child, style first: \(styleFirst)")
            scroll.setContentOffset(scroll.contentOffset, animated: false)
            p.reset()
        }
    }

    /// D14's writer under a 10 point band over a 6 point border: the scroll view's band is the 4 points past the border,
    /// so the child starts at the band's edge, the port is 104 tall, and the range still ends with the child's bottom at
    /// the padding edge.
    func testD14UnderABandTakesWhatTheBorderLeaves() throws {
        let (_, node, child, scroll, view) = termsScroller(band: 70, border: 6)
        XCTAssertEqual(scroll.frame, CGRect(x: 6, y: 6, width: 288, height: 228))
        XCTAssertEqual(scroll.adjustedContentInset.top, 4, accuracy: 0.01, "the band past the border")
        XCTAssertEqual(node.scrollMetricsValues()[1], 0, accuracy: 0.01)
        XCTAssertEqual(node.scrollMetricsValues()[5], 224, accuracy: 0.01, "clientHeight")
        XCTAssertEqual(child.convert(child.bounds, to: view).minY, 70, accuracy: 0.01, "the child at the band's edge")
        let end = scroll.contentSize.height + scroll.adjustedContentInset.bottom - scroll.bounds.height
        scroll.contentOffset.y = end
        view.layoutIfNeeded()
        XCTAssertEqual(node.scrollMetricsValues()[1], 376, accuracy: 0.01, "scrollTop at the end")
        XCTAssertEqual(child.convert(child.bounds, to: view).maxY, 60 + 240 - 6, accuracy: 0.01, "the child's bottom at the padding edge")
    }

    /// A bordered scroller in a bordered scroller: each scroll view at its padding box, each strip its own scroll
    /// view's, neither node clipping, and the leaf where both offsets put it.
    func testNestedBorderedScrollers() throws {
        let (p, outer, _, outerScroll) = scroller(["border_width": 8.0])
        p.apply(wireBatch([
            ["op": "create", "id": 4, "kind": "view", "style": ["overflow_x": "auto", "overflow_y": "auto", "border_width": 6.0]],
            ["op": "create", "id": 5, "kind": "view", "style": ["background_color": [0, 255, 0, 255]]],
            ["op": "create", "id": 6, "kind": "view"],
            ["op": "children", "id": 4, "ids": [5]], ["op": "children", "id": 2, "ids": [4, 6]],
            ["op": "frame", "id": 4, "x": 8, "y": 8, "w": 104, "h": 80], ["op": "frame", "id": 5, "x": 6, "y": 6, "w": 92, "h": 400],
            ["op": "content", "id": 4, "w": 104, "h": 412],
            ["op": "frame", "id": 6, "x": 8, "y": 88, "w": 104, "h": 220], ["op": "content", "id": 2, "w": 120, "h": 316],
        ]))
        let inner = try XCTUnwrap(p.views[4]), innerScroll = try XCTUnwrap(inner.scroll), leaf = try XCTUnwrap(p.views[5])
        let w = try XCTUnwrap(window)
        w.layoutIfNeeded()
        XCTAssertEqual(innerScroll.frame, CGRect(x: 6, y: 6, width: 92, height: 68))
        XCTAssertTrue(outer.hitTest(CGPoint(x: 11, y: 48), with: nil) === innerScroll, "the inner strip is the inner scroll view's")
        XCTAssertTrue(outer.hitTest(CGPoint(x: 4, y: 48), with: nil) === outerScroll, "the outer strip the outer's")
        XCTAssertFalse(outer.layer.masksToBounds); XCTAssertFalse(inner.layer.masksToBounds)
        outerScroll.contentOffset.y = 20; innerScroll.contentOffset.y = 50
        w.layoutIfNeeded()
        XCTAssertEqual(leaf.convert(leaf.bounds, to: w).minY, 14 - 70, accuracy: 0.01)
        let metrics = inner.scrollMetricsValues()
        XCTAssertEqual(metrics[1], 50, accuracy: 0.01); XCTAssertEqual(metrics[5], 68, accuracy: 0.01); XCTAssertEqual(metrics[3], 400, accuracy: 0.01)
    }

    /// A bordered reversed column (`column-reverse`, its content from -196): it opens at its end, the child's bottom at
    /// the padding edge, and scrolls to its start, the child's top there.
    func testABorderedReversedColumn() throws {
        let (p, node, child, scroll) = scroller(["border_width": 8.0])
        p.apply(wireBatch([["op": "frame", "id": 3, "x": 8, "y": -188, "w": 104, "h": 300],
                           ["op": "content", "id": 2, "x": 0, "y": -196, "w": 120, "h": 316]]))
        let w = try XCTUnwrap(window)
        w.layoutIfNeeded()
        XCTAssertEqual(scroll.contentShift.y, 196, accuracy: 0.01)
        XCTAssertEqual(scroll.contentSize.height, 300, accuracy: 0.01)
        XCTAssertEqual(scroll.contentOffset.y, 196, accuracy: 0.01)
        XCTAssertEqual(node.scrollMetricsValues()[1], 0, accuracy: 0.01)
        XCTAssertEqual(child.convert(child.bounds, to: w).maxY, 112, accuracy: 0.01, "the child's bottom at the padding edge")
        scroll.contentOffset.y = 0
        w.layoutIfNeeded()
        XCTAssertEqual(node.scrollMetricsValues()[1], -196, accuracy: 0.01)
        XCTAssertEqual(child.convert(child.bounds, to: w).minY, 8, accuracy: 0.01, "its top at the padding edge")
    }

    /// A scroller with its own bars keeps its scroll view at the border box, as before: the kernel merges its bars'
    /// depth with an outer reservation on an edge, which the host cannot place against the padding box. Its bars'
    /// paint and touches agree in its corner, and once its last bar leaves with an exit, its holder goes and the scroll
    /// view moves to the padding box.
    func testAScrollerWithItsOwnBarsKeepsTheBorderBox() throws {
        let (p, node, child, scroll) = scroller(["border_width": 8.0, "border_radius": 40.0, "overflow_x": "hidden"])
        let w = try XCTUnwrap(window)
        XCTAssertEqual(scroll.frame, CGRect(x: 8, y: 8, width: 104, height: 104), "no bars: the padding box")
        XCTAssertFalse(node.layer.masksToBounds, "with one rounded clip")
        p.apply(wireBatch([
            ["op": "create", "id": 4, "kind": "view", "style": ["background_color": [255, 0, 0, 255], "safe_area_bar": "top"]],
            ["op": "children", "id": 2, "ids": [3, 4]],
            ["op": "frame", "id": 4, "x": 8, "y": 8, "w": 104, "h": 20],
        ]))
        ScrollportBars.set([4], in: p)
        let bar = try XCTUnwrap(p.views[4])
        XCTAssertTrue(bar.superview === node.scrollportHolder)
        XCTAssertEqual(scroll.frame, CGRect(x: 0, y: 0, width: 120, height: 120), "a bar: the border box")
        XCTAssertEqual(scroll.portInset, .zero)
        let red = try shot(node, bar)(13, 13) == [255, 0, 0, 255]
        XCTAssertEqual(node.hitTest(CGPoint(x: 13, y: 13), with: nil) === bar, red, "the bar takes a touch where it shows")
        var rows = ScrollInsetsIOS.Rows(); rows.adjustment = .never
        func port() -> CGRect { scroll.convert(scroll.bounds.inset(by: scroll.adjustedContentInset), to: node) }
        // Its own top bar's 20 points and an outer 30 at the bottom; then an outer 40 at the top past the bar
        XCTAssertTrue(ScrollInsetsIOS.write(scroll, in: w, terms: ScrollTerms(reserved: [20, nil, 30, nil], bandReaches: [false, false, false, false]), rows: rows))
        XCTAssertEqual(port().maxY, 90, accuracy: 0.1, "the outer reservation ends 30 points above the box's bottom")
        scroll.contentOffset.y = -scroll.adjustedContentInset.top
        w.layoutIfNeeded()
        XCTAssertEqual(child.convert(child.bounds, to: node).minY, 28, accuracy: 0.1, "the content starts below the bar")
        XCTAssertTrue(ScrollInsetsIOS.write(scroll, in: w, terms: ScrollTerms(reserved: [40, nil, nil, nil], bandReaches: [false, false, false, false]), rows: rows))
        XCTAssertEqual(port().minY, 40, accuracy: 0.1, "an outer reservation past the bar counts from the box's edge")
        // The bar leaves with an exit and no new terms: while it still paints, the border box and its corner clip stay;
        // its holder goes as the exit ends, and the insets are written against the padding box, where the outer 30 at
        // the bottom loses the border
        XCTAssertTrue(ScrollInsetsIOS.write(scroll, in: w, terms: ScrollTerms(reserved: [nil, nil, 30, nil], bandReaches: [false, false, false, false]), rows: rows))
        scroll.contentOffset.y = -scroll.adjustedContentInset.top
        let before = try shot(node, bar)(9, 9)
        p.beginExit(4)
        p.apply(wireBatch([["op": "children", "id": 2, "ids": [3]]]))
        ScrollportBars.set([], in: p)
        XCTAssertTrue(bar.superview === node.scrollportHolder, "the bar still paints in its holder")
        XCTAssertEqual(scroll.frame, CGRect(x: 0, y: 0, width: 120, height: 120), "the border box while it does")
        let during = try shot(node, bar)
        XCTAssertEqual(during(9, 9), before, "its corner stays clipped through the exit")
        XCTAssertEqual(during(60, 16), [255, 0, 0, 255], "and it paints")
        XCTAssertTrue(p.endExit(4))
        XCTAssertNil(node.scrollportHolder, "no holder outlives its last bar")
        XCTAssertEqual(scroll.frame, CGRect(x: 8, y: 8, width: 104, height: 104), "and the scroll view is at the padding box")
        XCTAssertEqual(port().maxY, 90, accuracy: 0.1, "its insets written against it")
        XCTAssertFalse(node.layer.masksToBounds)
    }

    /// A scroller with an additive reservation over a live band keeps its scroll view at the border box, as before,
    /// where UIKit measures the band at the border edge: the port starts at the band's depth plus the reservation's,
    /// and follows the band as it shrinks with the same terms.
    func testAnAdditiveReservationKeepsTheBorderBox() throws {
        let (p, node, _, scroll, view) = termsScroller(band: 66, border: 8)
        XCTAssertEqual(scroll.frame.minY, 8, "no additive term: the padding box")
        let terms: [String: Any] = ["reach": [0.0, 0.0, 0.0, 0.0], "reserved": [14.0, NSNull(), NSNull(), NSNull()], "bandExtra": [4.0, NSNull(), NSNull(), NSNull()],
                                    "keyboard": [0.0, 0.0, 0.0, 0.0], "bandReaches": [true, true, true, true], "container": [true, true, true, true]]
        p.apply(wireBatch([["op": "scrollTerms", "id": 1, "scrollTerms": terms]]))
        func port() -> CGRect { scroll.convert(scroll.bounds.inset(by: scroll.adjustedContentInset), to: node) }
        XCTAssertEqual(scroll.frame, CGRect(x: 0, y: 0, width: 300, height: 240), "an additive term: the border box")
        XCTAssertEqual(port().minY, 10, accuracy: 0.1, "a 6 point band and the 4 point reservation")
        view.ordinaryBand = UIEdgeInsets(top: 63, left: 0, bottom: 0, right: 0)
        _ = scroll.rewriteApplied?()
        XCTAssertEqual(port().minY, 7, accuracy: 0.1, "the band down to 3 points, with no new terms")
    }

    /// A style-only border change on a scroller over a keyboard toolbar (`overlays-content`) takes the keyboard's term
    /// out of its content's least height against the new port, as the insets take it.
    func testAPortChangeKeepsTheKeyboardFloorWithItsInsets() throws {
        let (p, node, _, scroll, _) = termsScroller(border: 8)
        p.apply(wireBatch([["op": "props", "id": 1, "set": ["interactiveWidget": "overlays-content"]]]))
        XCTAssertEqual(p.keyboardPolicy, "overlays-content")
        let terms: [String: Any] = ["reach": [0.0, 0.0, 0.0, 0.0], "reserved": [NSNull(), NSNull(), NSNull(), NSNull()],
                                    "keyboard": [0.0, 0.0, 30.0, 0.0], "bandReaches": [false, false, false, false], "container": [true, true, true, true]]
        p.apply(wireBatch([["op": "scrollTerms", "id": 1, "scrollTerms": terms]]))
        XCTAssertEqual(node.extras?.keyboardInset, 22)
        XCTAssertEqual(scroll.adjustedContentInset.bottom, 22, accuracy: 0.1)
        p.apply(wireBatch([["op": "style", "id": 1, "style": ["overflow_y": "scroll", "border_width": 4.0]]]))
        XCTAssertEqual(scroll.adjustedContentInset.bottom, 26, accuracy: 0.1)
        XCTAssertEqual(node.extras?.keyboardInset, 26, "the floor follows the port")
    }

    /// A port owed while no batch is left to drain it, as the owner loop leaves one at its cap, settles at once on the
    /// frame its writer placed: a reach that moves the scroll view off its padding box takes its port with it.
    func testAPortOwedOutsideABatchSettles() throws {
        let (p, node, _, scroll) = scroller(["border_width": 8.0])
        XCTAssertEqual(scroll.portInset.top, 8)
        p.owners.noteCoverDirty(node.id)
        XCTAssertTrue(node.scrollFrameDeferred, "a write still owed")
        node.setReach(UIEdgeInsets(top: 20, left: 0, bottom: 0, right: 0))
        XCTAssertEqual(scroll.portInset, .zero, "the reached scroll view is at no padding box")
        XCTAssertEqual(scroll.frame, node.laidOutBox.inset(by: UIEdgeInsets(top: -20, left: 0, bottom: 0, right: 0)))
        node.setReach(.zero)
        XCTAssertEqual(scroll.portInset.top, 8)
        XCTAssertEqual(scroll.frame, CGRect(x: 8, y: 8, width: 104, height: 104))
        XCTAssertFalse(p.scrollPortOwed.contains(node.id), "nothing is left owed")
    }

    /// A reach that takes the scroll view off its padding box at the end of its range keeps the range valid between
    /// the frame's and the content's writes: no scroll event reports a clamp.
    func testAReachAtTheEndReportsNoClamp() throws {
        let (p, node, _, scroll, _) = termsScroller(border: 8)
        scroll.contentOffset.y = 360
        window?.layoutIfNeeded()
        XCTAssertEqual(scroll.contentOffset.y, 360, accuracy: 0.1)
        var reported: [Double] = [], offsets: [CGFloat] = []
        p.onScrolled = { id, _, y in if id == 1 { reported.append(y) } }
        let watch = scroll.observe(\.contentOffset, options: [.new]) { _, change in change.newValue.map { offsets.append($0.y) } }
        defer { p.onScrolled = nil; watch.invalidate() }
        let terms: [String: Any] = ["reach": [0.0, 0.0, 10.0, 0.0], "reserved": [NSNull(), NSNull(), 10.0, NSNull()],
                                    "keyboard": [0.0, 0.0, 0.0, 0.0], "bandReaches": [false, false, false, false], "container": [true, true, true, true]]
        p.apply(wireBatch([["op": "scrollTerms", "id": 1, "scrollTerms": terms]]))
        XCTAssertEqual(node.reach.bottom, 10)
        XCTAssertEqual(scroll.frame.height, 250, accuracy: 0.1)
        XCTAssertEqual(scroll.adjustedContentInset.bottom, 10, accuracy: 0.1)
        XCTAssertEqual(scroll.contentOffset.y, 360, accuracy: 0.1)
        XCTAssertFalse(reported.contains { $0 < 359.9 }, "reported \(reported)")
        XCTAssertFalse(offsets.contains { $0 < 359.9 }, "no offset between the writes is clamped: \(offsets)")
    }

    /// A reach that brings its scroll view back to the padding box at the end of its range, where the frame leaves the
    /// window's top band, keeps the offset through every write.
    func testAReachWithdrawnAtTheEndKeepsTheOffset() throws {
        let (p, node, child, scroll, _) = termsScroller(border: 8)
        let reached: [String: Any] = ["reach": [0.0, 0.0, 10.0, 0.0], "reserved": [NSNull(), NSNull(), 10.0, NSNull()],
                                      "keyboard": [0.0, 0.0, 0.0, 0.0], "bandReaches": [false, false, false, false], "container": [true, true, true, true]]
        p.apply(wireBatch([["op": "scrollTerms", "id": 1, "scrollTerms": reached]]))
        scroll.contentOffset.y = 360
        window?.layoutIfNeeded()
        let place = child.convert(child.bounds, to: node).minY
        var offsets: [CGFloat] = [], reported: [Double] = []
        p.onScrolled = { id, _, y in if id == 1 { reported.append(y) } }
        let watch = scroll.observe(\.contentOffset, options: [.new]) { _, change in change.newValue.map { offsets.append($0.y) } }
        defer { p.onScrolled = nil; watch.invalidate() }
        p.apply(wireBatch([terms()]))
        XCTAssertEqual(scroll.frame, CGRect(x: 8, y: 8, width: 284, height: 224))
        XCTAssertEqual(scroll.contentOffset.y, 360, accuracy: 0.1)
        XCTAssertEqual(scroll.adjustedContentInset.bottom, 0, accuracy: 0.1)
        XCTAssertEqual(child.convert(child.bounds, to: node).minY, place, accuracy: 0.1)
        XCTAssertFalse(offsets.contains { abs($0 - 360) > 0.1 }, "offsets between the writes: \(offsets)")
        XCTAssertFalse(reported.contains { abs($0 - 360) > 0.1 }, "reported \(reported)")
    }

    /// A port still owed as a present-only pass ends settles with that pass, not with the next full batch.
    func testAPresentOnlyPassSettlesAnOwedPort() throws {
        let (p, node, _, scroll) = scroller(["border_width": 8.0])
        XCTAssertEqual(scroll.frame, CGRect(x: 8, y: 8, width: 104, height: 104))
        node.style["border_width"] = .number(4)
        p.scrollPortOwed.insert(node.id)
        p.apply(wireBatch([["op": "present", "id": 3, "property": "opacity", "x": 0.5]]))
        XCTAssertEqual(scroll.frame, CGRect(x: 4, y: 4, width: 112, height: 112), "the pass settled the port")
        XCTAssertEqual(scroll.portInset.top, 4)
        XCTAssertFalse(p.scrollPortOwed.contains(node.id))
    }

    /// The port's move takes back the band UIKit adds as a reach moves the frame into the window's top band, and back
    /// out of it, through D14's writer, which holds the scroller's content inset: no other setter writes it.
    func testAReachsBandIsTakenBackByD14sWriter() throws {
        #if EXACT_INSPECT
        let (p, _, _, scroll, owner) = termsScroller(border: 8)
        // The padding edge starts exactly at the safe area on every device.
        // When reach restores the border box, its top crosses the band by 8.
        let y = Double(owner.safeAreaInsets.top) - 8
        p.apply(wireBatch([["op": "frame", "id": 1, "x": 0.0, "y": y, "w": 300.0, "h": 240.0]]))
        window?.layoutIfNeeded()
        XCTAssertEqual(scroll.safeAreaInsets.top, 0, accuracy: 0.1)
        XCTAssertTrue(scroll.writtenWhole)
        scroll.contentOffset.y = 360
        window?.layoutIfNeeded()
        let previous = ScrollInsetsIOS.foreignWrites
        ScrollInsetsIOS.foreignWrites = []
        defer { ScrollInsetsIOS.foreignWrites = previous }
        let reached: [String: Any] = ["reach": [0.0, 0.0, 10.0, 0.0], "reserved": [NSNull(), NSNull(), 10.0, NSNull()],
                                      "keyboard": [0.0, 0.0, 0.0, 0.0], "bandReaches": [false, true, true, true], "container": [true, true, true, true]]
        p.apply(wireBatch([["op": "scrollTerms", "id": 1, "scrollTerms": reached]]))
        XCTAssertEqual(scroll.contentOffset.y, 360, accuracy: 0.1)
        XCTAssertEqual(scroll.safeAreaInsets.top, 8, accuracy: 0.1, "the reached frame lies 8 points into the window's band")
        XCTAssertEqual(scroll.contentInset.top, -8, accuracy: 0.1)
        XCTAssertEqual(scroll.adjustedContentInset.top, 0, accuracy: 0.1, "the band the terms ignore stays out")
        XCTAssertEqual(ScrollInsetsIOS.foreignWrites, [], "D14's writer holds the content inset")
        p.apply(wireBatch([terms()]))
        XCTAssertEqual(scroll.contentInset.top, 0, accuracy: 0.1)
        XCTAssertEqual(scroll.contentOffset.y, 360, accuracy: 0.1)
        XCTAssertEqual(ScrollInsetsIOS.foreignWrites, [], "and on the way back")
        #else
        throw XCTSkip("n/a: D14's ownership check is a development build's")
        #endif
    }

    /// A reach that moves the port's bottom into the window's band while the scroller refreshes keeps the refresh room
    /// UIKit holds in `contentInset.top`: the port's move takes back only the band, and D14's next write still finds
    /// that room above what it wrote.
    func testAReachDuringARefreshKeepsTheRefreshRoom() throws {
        let (p, node, _, scroll, owner) = termsScroller(border: 8)
        let w = try XCTUnwrap(window), root = try XCTUnwrap(w.rootViewController)
        p.apply(wireBatch([["op": "frame", "id": 1, "x": 0.0, "y": 80.0, "w": 300.0, "h": 240.0]]))
        root.additionalSafeAreaInsets.bottom = owner.bounds.maxY - owner.safeAreaInsets.bottom - 322
        w.layoutIfNeeded()
        p.apply(wireBatch([terms()]))
        XCTAssertTrue(scroll.writtenWhole)
        XCTAssertEqual(scroll.safeAreaInsets.top, 0, accuracy: 0.1)
        XCTAssertEqual(scroll.safeAreaInsets.bottom, 0, accuracy: 0.1)
        let writtenTop = try XCTUnwrap(scroll.written?.content.top)
        node.handlers.insert("refresh")
        node.props["refreshing"] = "true"
        node.updateRefresh()
        let control = try XCTUnwrap(scroll.refreshControl)
        control.beginRefreshing()
        defer { control.endRefreshing() }
        w.layoutIfNeeded()
        // UIKit's refresh room in its `contentInset.top` form, as the D14 refresh test models it
        scroll.contentInset.top = writtenTop + 60
        let room = scroll.adjustedContentInset.top
        #if EXACT_INSPECT
        let previous = ScrollInsetsIOS.foreignWrites
        ScrollInsetsIOS.foreignWrites = []
        defer { ScrollInsetsIOS.foreignWrites = previous }
        #endif
        let reached: [String: Any] = ["reach": [0.0, 0.0, 10.0, 0.0], "reserved": [NSNull(), NSNull(), 10.0, NSNull()],
                                      "keyboard": [0.0, 0.0, 0.0, 0.0], "bandReaches": [true, true, true, true], "container": [true, true, true, true]]
        p.apply(wireBatch([["op": "scrollTerms", "id": 1, "scrollTerms": reached]]))
        XCTAssertTrue(control.isRefreshing)
        XCTAssertEqual(scroll.frame.maxY, 250, accuracy: 0.1)
        XCTAssertEqual(scroll.safeAreaInsets.top, 0, accuracy: 0.1, "the top band stays empty")
        XCTAssertEqual(scroll.safeAreaInsets.bottom, 8, accuracy: 0.1, "the reached frame lies 8 points into the bottom band")
        XCTAssertEqual(scroll.written?.content.top ?? .nan, writtenTop, accuracy: 0.1, "D14's record leaves out the refresh room")
        scroll.rewrite?()
        XCTAssertTrue(control.isRefreshing)
        XCTAssertEqual(scroll.contentInset.top, writtenTop + 60, accuracy: 0.1, "the refresh room stays in the content inset")
        XCTAssertEqual(scroll.adjustedContentInset.top, room, accuracy: 0.1, "and in the adjusted inset")
        #if EXACT_INSPECT
        XCTAssertEqual(ScrollInsetsIOS.foreignWrites, [], "D14's writer holds the content inset")
        #endif
    }
}
#endif
