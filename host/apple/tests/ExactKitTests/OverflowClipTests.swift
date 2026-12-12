import XCTest
@testable import ExactKit
@testable import ExactSurfaces
#if os(iOS)
import UIKit
#else
import AppKit
#endif

class OverflowClipTests: XCTestCase {
    override class func setUp() { super.setUp(); ExactSurfaces.install() }
    private func style(_ x: Bool) -> NodeStyle {
        ["overflow_x": x ? "clip" : "visible", "overflow_y": x ? "visible" : "clip",
         "border_radius": 16, "border_width": 2, "border_color_top": [0, 0, 255, 255]]
    }

    func testScaleTracksKeepSeparateOverflowExtrema() {
        let parent = CALayer(), child = CALayer()
        parent.bounds = CGRect(x: 0, y: 0, width: 200, height: 200)
        child.bounds = CGRect(x: 0, y: 0, width: 100, height: 100)
        child.anchorPoint = .zero
        parent.addSublayer(child)
        for (axis, values) in [("x", [1.0, -2.0]), ("y", [1.0, 0.1])] {
            let track = CAKeyframeAnimation(keyPath: "transform.scale.\(axis)")
            track.values = values
            child.add(track, forKey: axis)
        }
        let reach = OverflowPaint.inParent(child.bounds, of: child)
        XCTAssertEqual(reach.minX, -200, accuracy: 1e-6)
        XCTAssertEqual(reach.maxX, 100, accuracy: 1e-6)
        XCTAssertEqual(reach.minY, 0, accuracy: 1e-6)
        XCTAssertEqual(reach.maxY, 100, accuracy: 1e-6)
    }

    func testOneAxisClipsPaintAndHitsWithOverlaysAndMaterials() throws {
        #if os(macOS)
        _ = NSApplication.shared
        #endif
        for kind in ["view", "canvas", "ultra-thin", "glass"] {
            for x in [true, false] {
                let p = Presenter()
                let root = NodeView(id: 1, kind: "view", presenter: p)
                root.frame = CGRect(x: 0, y: 0, width: 200, height: 200)
                root.applyStyle(["background_color": [255, 255, 255, 255]])
                #if os(iOS)
                let window = UIWindow(frame: root.bounds)
                window.addSubview(root)
                window.makeKeyAndVisible()
                defer { window.isHidden = true }
                #else
                let window = NSWindow(contentRect: root.bounds, styleMask: [.borderless], backing: .buffered, defer: false)
                window.isReleasedWhenClosed = false
                window.contentView = root
                defer { window.close() }
                #endif
                let n = NodeView(id: 2, kind: kind == "canvas" ? "canvas" : "view", presenter: p)
                n.frame = CGRect(x: 50, y: 50, width: 40, height: 40)
                root.addSubview(n)
                if ["ultra-thin", "glass"].contains(kind) {
                    n.props["backgroundMaterial"] = kind
                    n.updateMaterial()
                }
                let child = NodeView(id: 3, kind: "view", presenter: p)
                child.frame = CGRect(x: -30, y: -30, width: 140, height: 140)
                child.applyStyle(["background_color": [255, 0, 0, 255]])
                n.container.addSubview(child)
                n.applyStyle(style(x))
                let box = try XCTUnwrap(n.clipBox, "\(kind), clip x: \(x)")
                XCTAssertFalse(n.clipsToBounds)
                XCTAssertTrue(child.isDescendant(of: box))
                if let overlay = n.overlay {
                    XCTAssertTrue(n.container === overlay)
                    XCTAssertTrue(child.canvasAbove === n)
                    XCTAssertTrue(overlay.canvasOverlayOwner === n)
                }
                if let material = n.materialView { XCTAssertFalse(child.isDescendant(of: material)) }
                for size: CGFloat in [40, 70] {
                    n.frame.size = CGSize(width: size, height: size)
                    #if os(iOS)
                    root.layoutIfNeeded()
                    #else
                    root.layoutSubtreeIfNeeded()
                    #endif
                    let visible = x ? CGPoint(x: 60, y: 30) : CGPoint(x: 30, y: 60)
                    let clipped = x ? CGPoint(x: 30, y: 60) : CGPoint(x: 60, y: 30)
                    XCTAssertTrue(hit(root, visible) === child, "\(kind), clip x: \(x)")
                    XCTAssertFalse(hit(root, clipped) === child)
                    XCTAssertTrue(hit(root, CGPoint(x: 53, y: 53)) === child, "one-axis clips have square corners")
                    XCTAssertFalse(hit(root, CGPoint(x: 51, y: 51)) === child, "the border is outside the clip")
                    XCTAssertTrue(hit(root, x ? CGPoint(x: 51, y: 70) : CGPoint(x: 70, y: 51)) === n,
                                  "the border remains the node's own hit")
                    XCTAssertEqual(x ? box.frame.width : box.frame.height, size - 4)
                    let image = try pixels(root)
                    XCTAssertEqual(image(visible), [255, 0, 0, 255], "\(kind), clip x: \(x)")
                    XCTAssertEqual(image(clipped), [255, 255, 255, 255])
                    XCTAssertEqual(image(CGPoint(x: 53, y: 53)), [255, 0, 0, 255])
                    XCTAssertEqual(image(CGPoint(x: 51, y: 51)), [255, 255, 255, 255])
                }
                if n.overlay != nil {
                    child.placement = [1, 0, 7, 0, 1, 13, 0, 0, 1, 0]
                    XCTAssertEqual(child.drawnPoint(.zero, in: root), CGPoint(x: 57, y: 63))
                    XCTAssertEqual(child.drawnRect(child.bounds, in: root), CGRect(x: 57, y: 63, width: 140, height: 140))
                    child.placement = [1, 0, -30, 0, 1, -30, 0, 0, 1, 0]
                    let visible = x ? CGPoint(x: 60, y: 30) : CGPoint(x: 30, y: 60)
                    XCTAssertTrue(hit(root, visible) === child)
                    XCTAssertFalse(hit(root, CGPoint(x: 51, y: 51)) === child)
                    let miss = x ? CGPoint(x: 60, y: 100_000) : CGPoint(x: 100_000, y: 60)
                    XCTAssertNil(hit(n, n.convert(miss, from: root)), "a canvas miss outside its box passes through")
                    XCTAssertEqual(child.local(root.convert(visible, to: nil)), child.convert(visible, from: root))
                    child.placement = nil
                }
                let frame = child.frame
                n.applyStyle(style(!x))
                XCTAssertTrue(n.clipBox === box)
                XCTAssertEqual(child.frame, frame)
                let visible = x ? CGPoint(x: 30, y: 60) : CGPoint(x: 60, y: 30)
                XCTAssertTrue(hit(root, visible) === child)
                XCTAssertEqual(try pixels(root)(visible), [255, 0, 0, 255])
                n.applyStyle([:])
                XCTAssertNil(n.clipBox)
                XCTAssertTrue(child.superview === n.container)
                XCTAssertEqual(child.frame, frame)
                if let overlay = n.overlay { XCTAssertTrue(overlay.superview === n) }
                n.applyStyle(style(x))
                XCTAssertNotNil(n.clipBox)
                XCTAssertTrue(child.superview === n.container)
                XCTAssertEqual(child.frame, frame)
                if let material = n.materialView {
                    var both = style(x)
                    both["overflow_x"] = "hidden"; both["overflow_y"] = "hidden"
                    both["box_shadow"] = [["o": [0, 2], "b": 4, "s": 0, "c": [0, 0, 0, 128]]]
                    n.applyStyle(both)
                    XCTAssertTrue(child.isDescendant(of: material), "both-axis clipping keeps native material hosting")
                    n.applyStyle(style(x))
                    XCTAssertFalse(child.isDescendant(of: material))
                    XCTAssertTrue(child.superview === n.container)
                }
            }
        }
    }

    func testNativeAnimationExtentsKeepVisibleOverflowPainted() throws {
        for x in [true, false] {
            try withClip(x) { p, root, node, child in
                XCTAssertEqual(try pixels(root)(CGPoint(x: 60, y: 60)), [255, 0, 0, 255], "static control")
                let key = x ? "transform.translation.y" : "transform.translation.x"
                p.boxAnimations.animations(child.id, ["specs": [["id": "move", "k": key, "s": 0.0, "d": 1.0,
                    "n": 1.0, "fill": 3, "t": [0.0, 1.0], "v": [0.0, 100.0]]]], layer: child.layer, clock: 0)
                let box = try XCTUnwrap(node.clipBox)
                XCTAssertGreaterThanOrEqual(x ? box.bounds.maxY : box.bounds.maxX, 120)
                for clock in [250.0, 750.0] {
                    p.svg?.seek(clock: clock); p.boxAnimations.seek(clock: clock)
                    CATransaction.flush()
                    let end = Date(timeIntervalSinceNow: 2)
                    func position() -> Double? {
                        #if os(iOS)
                        child.layer.presentation()?.value(forKeyPath: key) as? Double
                        #else
                        child.layer?.presentation()?.value(forKeyPath: key) as? Double
                        #endif
                    }
                    while abs((position() ?? -1) - clock / 10) > 0.001, Date() < end {
                        RunLoop.main.run(mode: .default, before: Date(timeIntervalSinceNow: 0.001))
                    }
                    XCTAssertEqual(try XCTUnwrap(position()), clock / 10, accuracy: 0.001)
                    let point = x ? CGPoint(x: 60, y: 60 + clock / 10) : CGPoint(x: 60 + clock / 10, y: 60)
                    XCTAssertEqual(try pixels(root)(point), [255, 0, 0, 255])
                }
                p.boxAnimations.animations(child.id, ["specs": [["id": "move", "k": key, "s": 0.0, "d": 1.0,
                    "n": 1.0, "fill": 3, "t": [0.0, 1.0], "v": [-100_000.0, 200_000.0]]]], layer: child.layer, clock: 0)
                XCTAssertLessThanOrEqual(x ? box.bounds.minY : box.bounds.minX, -100_000)
                XCTAssertGreaterThanOrEqual(x ? box.bounds.maxY : box.bounds.maxX, 200_020)
            }
        }
    }

    func testSceneOnlyUpdatesRefreshVisibleOverflow() throws {
        for x in [true, false] {
            try withClip(x) { p, root, node, child in
                child.applyStyle([:])
                let frame = child.frame
                for distance in [0, 80, -40] {
                    let dx = x ? 4 : distance, dy = x ? distance : 4
                    let shape: [String: Any] = ["id": 1, "n": 3, "o": 1,
                        "p": [0, dx, dy, 1, dx + 16, dy, 1, dx + 16, dy + 16, 1, dx, dy + 16, 3],
                        "f": [255, 0, 0, 255], "w": 0]
                    p.svg?.scene(child.id, ["scene": ["box": [0, 0, 20, 20], "t": [1, 0, 0, 1, 0, 0], "els": [shape]]],
                                layer: child.layer, dark: false, clock: 0, limit: nil, tint: nil)
                    let point = CGPoint(x: 50 + dx + 8, y: 50 + dy + 8)
                    XCTAssertEqual(child.frame, frame)
                    XCTAssertTrue(try XCTUnwrap(node.clipBox).bounds.contains(node.convert(point, from: root)))
                    XCTAssertEqual(try pixels(root)(point), [255, 0, 0, 255])
                }
            }
        }
    }

    func testConsecutiveSurfaceResizesRefreshAncestorClips() throws {
        for x in [true, false] {
            try withClip(x) { _, root, node, child in
                child.frame.origin = x ? CGPoint(x: 4, y: 50) : CGPoint(x: 50, y: 4)
                // The intended 40-point surface overshoots to 45 before settling.
                for resize: CGFloat in [10, 20, 25, 15, 0] {
                    child.layoutResize = x ? CGSize(width: 0, height: resize) : CGSize(width: resize, height: 0)
                    child.applyTransform()
                    child.applySurface()
                    let point = x ? CGPoint(x: 60, y: 100 + 20 + resize - 3) : CGPoint(x: 100 + 20 + resize - 3, y: 60)
                    XCTAssertTrue(try XCTUnwrap(node.clipBox).bounds.contains(node.convert(point, from: root)))
                    XCTAssertEqual(try pixels(root)(point), [255, 0, 0, 255], "surface resize: \(resize)")
                }
            }
        }
    }

    func testDropShadowExtendsTheClipAndRefreshesWithItsFilter() throws {
        for x in [true, false] {
            try withClip(x) { _, root, node, child in
                for distance in [80.0, -40.0] {
                    let dx = x ? 0 : distance, dy = x ? distance : 0
                    let region = [-3 + min(dx, 0), -3 + min(dy, 0), 6 + abs(dx), 6 + abs(dy)]
                    let program = region + [1, 6, -1, -3, -1e6, -1e6, 2e6, 2e6, 0, 1, 1, dx, dy, 1, 0, 0, 1]
                    child.applyStyle(["background_color": [0, 0, 255, 255],
                        "filter": .object(["p": .array(program.map(BatchValue.number))])])
                    child.renderFilter()
                    let point = x ? CGPoint(x: 60, y: 60 + distance) : CGPoint(x: 60 + distance, y: 60)
                    XCTAssertTrue(try XCTUnwrap(node.clipBox).bounds.contains(node.convert(point, from: root)))
                }
                child.frame.origin = x ? CGPoint(x: 0, y: 20) : CGPoint(x: 20, y: 0)
                for sigma in [12.0, 24.0] {
                    let region = [-3 * sigma, -3 * sigma, 6 * sigma, 6 * sigma]
                    let program = region + [1, 6, -1, -3, -1e6, -1e6, 2e6, 2e6, 0, sigma, sigma, 0, 0, 1, 0, 0, 1]
                    child.applyStyle(["background_color": [0, 0, 255, 255],
                        "filter": .object(["p": .array(program.map(BatchValue.number))])])
                    child.renderFilter()
                    let point = x ? CGPoint(x: 60, y: 100) : CGPoint(x: 100, y: 60)
                    node.applyStyle([:])
                    let reference = try pixels(root)(point)
                    XCTAssertEqual(reference[0], 255)
                    XCTAssertLessThan(reference[2], 250, "the unclipped control contains a red shadow")
                    node.applyStyle(style(x))
                    XCTAssertEqual(try pixels(root)(point), reference, "clip x: \(x), blur: \(sigma)")
                }
            }
        }
    }

    func testLayoutResizeClipsOnlyTheAuthoredAxis() throws {
        for x in [true, false] {
            try withClip(x) { _, root, node, child in
                child.frame = CGRect(x: -30, y: -30, width: 140, height: 140)
                for resize: CGFloat in [20, -10] {
                    node.layoutResize = CGSize(width: resize, height: resize)
                    node.applySurface()
                    let point = x ? CGPoint(x: 60, y: 30) : CGPoint(x: 30, y: 60)
                    XCTAssertTrue(hit(root, point) === child)
                    XCTAssertEqual(try pixels(root)(point), [255, 0, 0, 255])
                    let edge = x ? CGPoint(x: 87 + resize, y: 30) : CGPoint(x: 30, y: 87 + resize)
                    XCTAssertTrue(hit(root, edge) === child)
                    XCTAssertEqual(try pixels(root)(edge), [255, 0, 0, 255])
                    let clipped = x ? CGPoint(x: 91 + resize, y: 60) : CGPoint(x: 60, y: 91 + resize)
                    XCTAssertFalse(hit(root, clipped) === child)
                    XCTAssertEqual(try pixels(root)(clipped), [255, 255, 255, 255])
                }
                node.layoutResize = .zero
                node.applySurface()
                XCTAssertEqual(try pixels(root)(x ? CGPoint(x: 60, y: 30) : CGPoint(x: 30, y: 60)), [255, 0, 0, 255])
            }
        }
    }

    func testAgentReportsOverflowClippingOnOnlyTheAuthoredAxis() throws {
        #if os(macOS)
        _ = NSApplication.shared
        #endif
        let session = ExactApp.shared.makeSession(label: "overflow-visibility")
        defer { session.destroy() }
        XCTAssertNil(session.boot(plan: try fixturePlan("SURFACE_PAIRS"), size: CGSize(width: 200, height: 200)).error)
        let p = session.presenter
        #if os(iOS)
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 200, height: 200))
        window.addSubview(p.viewport); window.makeKeyAndVisible()
        defer { window.isHidden = true }
        #else
        let window = NSWindow(contentRect: CGRect(x: 0, y: 0, width: 200, height: 200), styleMask: [.borderless], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false; window.contentView = p.viewport
        defer { window.close() }
        #endif
        let node = try XCTUnwrap(p.views.values.first { $0.props["testId"] == "plain" })
        let child = try XCTUnwrap(p.views.values.first { $0.props["testId"] == "grouped" })
        node.container.addSubview(child)
        node.frame = CGRect(x: 50, y: 50, width: 40, height: 40)
        let agent = Agent(session: session)
        for x in [true, false] {
            node.applyStyle(style(x))
            for outsideClippedAxis in [false, true] {
                let offset = x != outsideClippedAxis ? CGPoint(x: 10, y: 80) : CGPoint(x: 80, y: 10)
                child.frame = CGRect(origin: offset, size: CGSize(width: 20, height: 20))
                let reply = agent.layout(["id": Int(child.id)])
                let detail = try XCTUnwrap(reply["node"] as? [String: Any], "\(reply)")
                let visible = try XCTUnwrap(detail["visible"] as? [String: Any])
                XCTAssertEqual(visible["clipped"] as? Bool, outsideClippedAxis)
            }
        }
    }

    /// A child's hit slop past the node on the visible axis takes the touch;
    /// past the clipped edge it does not.
    func testHitSlopReachesPastTheNodeOnlyOnTheVisibleAxis() throws {
        for x in [true, false] {
            try withClip(x) { _, root, _, child in
                child.frame = x ? CGRect(x: 0, y: 20, width: 20, height: 20) : CGRect(x: 20, y: 0, width: 20, height: 20)
                child.applyStyle(["background_color": [255, 0, 0, 255], "hit_slop_top": 10, "hit_slop_right": 10,
                                  "hit_slop_bottom": 10, "hit_slop_left": 10])
                let visible = x ? CGPoint(x: 60, y: 95) : CGPoint(x: 95, y: 60)
                XCTAssertTrue(hit(root, visible) === child, "visible axis, clip x: \(x)")
                child.frame = x ? CGRect(x: 20, y: 0, width: 20, height: 20) : CGRect(x: 0, y: 20, width: 20, height: 20)
                let clipped = x ? CGPoint(x: 95, y: 60) : CGPoint(x: 60, y: 95)
                XCTAssertFalse(hit(root, clipped) === child, "clipped axis, clip x: \(x)")
            }
        }
    }

    /// A stroke's miter reaches past its path's bounds by up to half its
    /// width times the miter limit.
    func testStrokeMitersExtendTheVisibleAxis() throws {
        for x in [true, false] {
            for animated in [false, true] {
                try withClip(x) { p, root, node, child in
                    child.applyStyle([:])
                    child.frame = x ? CGRect(x: 0, y: 0, width: 20, height: 40) : CGRect(x: 0, y: 0, width: 40, height: 20)
                    // A spike toward +y (or +x): its vertex is at 100, its
                    // miter tip at 150, and the stroke 4 points wide at 130.
                    let spike: [Double] = x ? [0, 0, 0, 1, 10, 100, 1, 20, 0] : [0, 0, 0, 1, 100, 10, 1, 0, 20]
                    var shape: [String: Any] = ["id": 1, "n": 3, "o": 1, "p": animated ? [0, 0, 0] : spike,
                        "s": [255, 0, 0, 255], "w": 10, "ml": 20]
                    // Animated, the model path is a point and the track holds the spike.
                    if animated {
                        shape["a"] = [["id": "spike", "k": "path", "s": 0.0, "d": 1.0, "n": 1.0, "fill": 3,
                                       "t": [0.0, 1.0], "v": [spike, spike]]]
                    }
                    p.svg?.scene(child.id, ["scene": ["box": [0, 0, 200, 200], "t": [1, 0, 0, 1, 0, 0], "els": [shape]]],
                                layer: child.layer, dark: false, clock: 0, limit: nil, tint: nil)
                    let tip = x ? CGPoint(x: 60, y: 50 + 130) : CGPoint(x: 50 + 130, y: 60)
                    XCTAssertTrue(try XCTUnwrap(node.clipBox).bounds.contains(node.convert(tip, from: root)),
                                  "clip x: \(x), animated: \(animated)")
                    if !animated { XCTAssertEqual(try pixels(root)(tip), [255, 0, 0, 255], "clip x: \(x)") }
                }
            }
        }
    }

    #if os(iOS)
    /// A press eases from the box's full size on the render server while
    /// the model already holds the pressed scale.
    func testPressEaseKeepsItsStartingGeometryUnclipped() throws {
        for x in [true, false] {
            try withClip(x) { _, _, node, child in
                child.frame = x ? CGRect(x: 0, y: 60, width: 20, height: 40) : CGRect(x: 60, y: 0, width: 40, height: 20)
                child.applyStyle(["background_color": [255, 0, 0, 255], "press_scale": 0.5])
                child.showPress(true)
                XCTAssertNotNil(child.layer.animation(forKey: "press"))
                let box = try XCTUnwrap(node.clipBox)
                XCTAssertGreaterThanOrEqual(x ? box.bounds.maxY : box.bounds.maxX, 100, "clip x: \(x)")
            }
        }
    }
    #endif

    private func withClip(_ x: Bool, _ body: (Presenter, NodeView, NodeView, NodeView) throws -> Void) throws {
        #if os(macOS)
        _ = NSApplication.shared
        #endif
        let p = Presenter()
        let root = NodeView(id: 1, kind: "view", presenter: p)
        root.frame = CGRect(x: 0, y: 0, width: 200, height: 200)
        root.applyStyle(["background_color": [255, 255, 255, 255]])
        #if os(iOS)
        let window = UIWindow(frame: root.bounds)
        window.addSubview(root); window.makeKeyAndVisible()
        defer { window.isHidden = true }
        #else
        let window = NSWindow(contentRect: root.bounds, styleMask: [.borderless], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false; window.contentView = root
        window.orderFront(nil)
        defer { window.close() }
        #endif
        let node = NodeView(id: 2, kind: "view", presenter: p)
        node.frame = CGRect(x: 50, y: 50, width: 40, height: 40)
        root.addSubview(node)
        node.applyStyle(style(x))
        let child = NodeView(id: 3, kind: "view", presenter: p)
        child.frame = CGRect(x: 0, y: 0, width: 20, height: 20)
        child.applyStyle(["background_color": [255, 0, 0, 255]])
        node.container.addSubview(child)
        #if os(macOS)
        root.layoutSubtreeIfNeeded(); window.displayIfNeeded()
        #endif
        XCTAssertEqual(try pixels(root)(CGPoint(x: 60, y: 60)), [255, 0, 0, 255], "untransformed paint")
        try body(p, root, node, child)
    }

    #if os(iOS)
    func testFlatRunsExtendTheVisibleAxisAfterTheirFramesChange() throws {
        for x in [true, false] {
            let p = Presenter()
            let root = NodeView(id: 1, kind: "view", presenter: p)
            root.frame = CGRect(x: 0, y: 0, width: 200, height: 200)
            root.applyStyle(["background_color": [255, 255, 255, 255]])
            p.views[1] = root
            let window = UIWindow(frame: root.bounds)
            window.addSubview(root); window.makeKeyAndVisible()
            defer { window.isHidden = true }
            let n = NodeView(id: 2, kind: "view", presenter: p)
            n.frame = CGRect(x: 50, y: 50, width: 40, height: 40)
            n.applyStyle(style(x)); root.addSubview(n); p.views[2] = n
            p.apply(wireBatch([
                ["op": "create", "id": 3, "kind": "view", "style": ["width": 20, "height": 20,
                    "background_color": [255, 0, 0, 255], "written": ["background_color"]]],
                ["op": "create", "id": 4, "kind": "view", "style": ["width": 20, "height": 20,
                    "background_color": [255, 0, 0, 255], "written": ["background_color"]]],
                ["op": "children", "id": 2, "ids": [3, 4]],
                ["op": "frame", "id": 3, "x": 0, "y": 0, "w": 20, "h": 20],
                ["op": "frame", "id": 4, "x": 0, "y": 0, "w": 20, "h": 20],
            ]))
            XCTAssertEqual(p.flats.leaves.count, 2)
            for distance: CGFloat in [100_000, -200_000] {
                p.apply(wireBatch([["op": "frame", "id": 4, "x": x ? 0 : distance,
                                   "y": x ? distance : 0, "w": 20, "h": 20]]))
                n.frame.origin = x ? CGPoint(x: 50, y: 50 - distance) : CGPoint(x: 50 - distance, y: 50)
                root.layoutIfNeeded()
                XCTAssertEqual(p.flats.leaves.count, 2)
                XCTAssertEqual(try pixels(root)(CGPoint(x: 60, y: 60)), [255, 0, 0, 255])
            }
        }
    }
    #endif

    func testVisibleOverflowHasNoFixedReachAndFollowsDescendantChanges() throws {
        #if os(macOS)
        _ = NSApplication.shared
        #endif
        for x in [true, false] {
            let p = Presenter()
            let root = NodeView(id: 1, kind: "view", presenter: p)
            root.frame = CGRect(x: 0, y: 0, width: 200, height: 200)
            root.applyStyle(["background_color": [255, 255, 255, 255]])
            #if os(iOS)
            let window = UIWindow(frame: root.bounds)
            window.addSubview(root); window.makeKeyAndVisible()
            defer { window.isHidden = true }
            #else
            let window = NSWindow(contentRect: root.bounds, styleMask: [.borderless], backing: .buffered, defer: false)
            window.isReleasedWhenClosed = false; window.contentView = root
            defer { window.close() }
            #endif
            let n = NodeView(id: 2, kind: "view", presenter: p)
            n.frame = CGRect(x: 50, y: 50, width: 40, height: 40)
            n.applyStyle(style(x)); root.addSubview(n)
            let branch = NodeView(id: 3, kind: "view", presenter: p)
            branch.frame = n.bounds; n.container.addSubview(branch)
            let child = NodeView(id: 4, kind: "view", presenter: p)
            child.frame = n.bounds
            child.applyStyle(["background_color": [255, 0, 0, 255]])
            branch.addSubview(child)
            for distance: CGFloat in [100_000, -200_000, 300_000] {
                child.frame.origin = x ? CGPoint(x: 0, y: distance) : CGPoint(x: distance, y: 0)
                n.frame.origin = x ? CGPoint(x: 50, y: 50 - distance) : CGPoint(x: 50 - distance, y: 50)
                #if os(iOS)
                root.layoutIfNeeded()
                #else
                root.layoutSubtreeIfNeeded()
                #endif
                XCTAssertTrue(hit(root, CGPoint(x: 60, y: 60)) === child)
                let image = try pixels(root)
                XCTAssertEqual(image(CGPoint(x: 60, y: 60)), [255, 0, 0, 255], "clip x: \(x), distance: \(distance)")
                XCTAssertEqual(image(CGPoint(x: 30, y: 30)), [255, 255, 255, 255])
            }
        }
    }

    func testPercentagePolygonFollowsTheBoxAndClipsChildren() throws {
        #if os(macOS)
        _ = NSApplication.shared
        #endif
        let p = Presenter()
        let root = NodeView(id: 1, kind: "view", presenter: p)
        root.frame = CGRect(x: 0, y: 0, width: 200, height: 200)
        root.applyStyle(["background_color": [255, 255, 255, 255]])
        #if os(iOS)
        let window = UIWindow(frame: root.bounds)
        window.addSubview(root); window.makeKeyAndVisible()
        defer { window.isHidden = true }
        #else
        let window = NSWindow(contentRect: root.bounds, styleMask: [.borderless], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false; window.contentView = root
        defer { window.close() }
        #endif
        let n = NodeView(id: 2, kind: "view", presenter: p)
        root.addSubview(n)
        n.applyStyle(["clip_path": ["shape": "polygon", "values": [0, 0, 0, 25, 0, 100, 0, 0, 0, 50, 0, 100], "rule": "nonzero"]])
        let child = NodeView(id: 3, kind: "view", presenter: p)
        child.applyStyle(["background_color": [0, 0, 255, 255]])
        n.container.addSubview(child)
        for size in [CGSize(width: 80, height: 60), CGSize(width: 160, height: 100)] {
            n.frame = CGRect(origin: .zero, size: size)
            child.frame = CGRect(x: 0, y: 0, width: size.width, height: 20)
            #if os(iOS)
            root.layoutIfNeeded()
            #else
            root.layoutSubtreeIfNeeded()
            #endif
            let path = try XCTUnwrap(n.clipPath)
            XCTAssertEqual(path.boundingBoxOfPath.size, size)
            XCTAssertFalse(path.contains(CGPoint(x: 2, y: 2)))
            XCTAssertTrue(path.contains(CGPoint(x: size.width / 2, y: 15)))
            let image = try pixels(root)
            XCTAssertEqual(image(CGPoint(x: 2, y: 2)), [255, 255, 255, 255])
            XCTAssertEqual(image(CGPoint(x: size.width / 2, y: 15)), [0, 0, 255, 255])
            XCTAssertEqual(image(CGPoint(x: size.width / 2, y: size.height / 2)), [255, 255, 255, 255])
            XCTAssertFalse(hit(root, CGPoint(x: 2, y: 2)) === child)
        }
        n.applyStyle(["background_color": [255, 0, 0, 255]])
        XCTAssertNil(n.clipPath)
    }

    func testBasicClipFollowsIntermediateSurfaceSizes() throws {
        #if os(macOS)
        _ = NSApplication.shared
        #endif
        for overflow in ["visible", "hidden"] {
            let p = Presenter()
            let root = NodeView(id: 3, kind: "view", presenter: p)
            root.frame = CGRect(x: 0, y: 0, width: 200, height: 200)
            root.applyStyle(["background_color": [255, 255, 255, 255]])
            #if os(iOS)
            let window = UIWindow(frame: root.bounds)
            window.addSubview(root); window.makeKeyAndVisible()
            defer { window.isHidden = true }
            #else
            let window = NSWindow(contentRect: root.bounds, styleMask: [.borderless], backing: .buffered, defer: false)
            window.isReleasedWhenClosed = false; window.contentView = root
            defer { window.close() }
            #endif
            let n = NodeView(id: 1, kind: "view", presenter: p)
            root.addSubview(n)
            n.frame = CGRect(x: 0, y: 0, width: 100, height: 100)
            n.applyStyle(["overflow_x": .string(overflow), "overflow_y": .string(overflow), "border_width": 8,
                "border_color_top": [255, 0, 0, 255],
                "clip_path": ["shape": "inset", "values": [0, 25, 0, 25, 0, 25, 0, 25,
                    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]]])
            let child = NodeView(id: 2, kind: "view", presenter: p)
            child.frame = root.bounds
            child.applyStyle(["background_color": [0, 0, 255, 255]])
            n.container.addSubview(child)
            for width: CGFloat in [100, 150, 175, 200, 175, 150, 100] {
                n.layoutResize = CGSize(width: width - 100, height: width - 100)
                n.applySurface()
                let box = CGRect(x: width / 4, y: width / 4, width: width / 2, height: width / 2)
                XCTAssertEqual(try XCTUnwrap(n.clipPath).boundingBoxOfPath, box)
                let image = try pixels(root)
                XCTAssertEqual(image(CGPoint(x: width / 2, y: width / 2)), [0, 0, 255, 255])
                XCTAssertEqual(image(CGPoint(x: width * 0.8, y: width / 2)), [255, 255, 255, 255])
                XCTAssertEqual(image(CGPoint(x: width * 0.7, y: width * 0.7)), [0, 0, 255, 255])
                XCTAssertTrue(hit(n, CGPoint(x: width * 0.7, y: width * 0.7)) === child, "overflow: \(overflow), width: \(width)")
                XCTAssertFalse(hit(n, CGPoint(x: width * 0.8, y: width / 2)) === child)
            }
        }
    }

    func testRoundedInsetsAndOvalsResolveAtTheReferenceSize() throws {
        let size = CGSize(width: 120, height: 80)
        let inset: BatchValue = ["shape": "inset", "values": [
            0, 10, 0, 5, 0, 10, 0, 5,
            0, 20, 8, 0, 0, 20, 8, 0,
            12, 0, 0, 30, 12, 0, 0, 30
        ]]
        let path = try XCTUnwrap(ClipPath.path(inset, size: size))
        XCTAssertEqual(path.boundingBoxOfPath, CGRect(x: 6, y: 8, width: 108, height: 64))
        XCTAssertFalse(path.contains(CGPoint(x: 7, y: 9)))
        XCTAssertTrue(path.contains(CGPoint(x: 60, y: 40)))
        let circle: BatchValue = ["shape": "circle", "values": [0, 50, 0, 50, 0, 40, 0, 40]]
        let c = try XCTUnwrap(ClipPath.path(circle, size: size))
        XCTAssertEqual(c.boundingBoxOfPath.width, hypot(120, 80) / sqrt(2) * 0.8, accuracy: 0.001)
        let ellipse: BatchValue = ["shape": "ellipse", "values": [0, 50, 0, 50, 0, 40, 0, 30]]
        XCTAssertEqual(try XCTUnwrap(ClipPath.path(ellipse, size: size)).boundingBoxOfPath,
                       CGRect(x: 12, y: 16, width: 96, height: 48))
    }

    /// A Metal-backed `canvas` with `overflow="hidden"` and `:focus-visible outline` moves both
    /// `metal` and `overlay` (in order) into `clipBox` so children stay clipped while the outward
    /// focus ring on `node.layer` stays unclipped, and restores both directly to `node` when removed.
    func testAMetalCanvasWithOverflowHiddenKeepsAuthoredFocusOutlineUnclipped() throws {
        #if os(macOS)
        _ = NSApplication.shared
        #endif
        let p = Presenter()
        let root = NodeView(id: 1, kind: "view", presenter: p)
        root.frame = CGRect(x: 0, y: 0, width: 200, height: 200)
        root.applyStyle(["background_color": [255, 255, 255, 255]])
        #if os(iOS)
        let window = UIWindow(frame: root.bounds)
        window.addSubview(root)
        window.isHidden = false
        defer { window.isHidden = true; root.removeFromSuperview() }
        #else
        let window = NSWindow(contentRect: root.bounds, styleMask: [.borderless], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = root
        defer { window.close() }
        #endif
        let n = NodeView(id: 2, kind: "canvas", presenter: p)
        n.frame = CGRect(x: 50, y: 50, width: 60, height: 60)
        root.addSubview(n)
        let metal = try XCTUnwrap(n.metal, "canvas created with Metal view")
        let overlay = try XCTUnwrap(n.overlay, "canvas created with overlay")
        let child = NodeView(id: 3, kind: "view", presenter: p)
        child.frame = CGRect(x: -20, y: -20, width: 100, height: 100)
        child.applyStyle(["background_color": [0, 200, 0, 255]])
        n.container.addSubview(child)
        let outlineStyle: NodeStyle = [
            "overflow_x": "hidden", "overflow_y": "hidden", "border_radius": 8,
            "looks": ["focus_visible": [
                "outline_style": "solid", "outline_width": 4,
                "outline_color": [255, 0, 0, 255],
            ]],
        ]
        n.applyStyle(n.presented(outlineStyle))
        let box = try XCTUnwrap(n.clipBox, "canvas with focus outline clips inside clipBox")
        XCTAssertFalse(n.clipsToBounds, "canvas layer stays unclipped for outward ring")
        XCTAssertTrue(box.clipsToBounds, "clipBox clips canvas content")
        XCTAssertTrue(metal.superview === box, "metal moved into clipBox")
        XCTAssertTrue(overlay.superview === box, "overlay moved into clipBox")
        XCTAssertTrue(metal.canvasMetalOwner === n)
        XCTAssertTrue(overlay.canvasOverlayOwner === n)
        let metalIndex = try XCTUnwrap(box.subviews.firstIndex(where: { $0 === metal }))
        let overlayIndex = try XCTUnwrap(box.subviews.firstIndex(where: { $0 === overlay }))
        XCTAssertLessThan(metalIndex, overlayIndex, "metal stays underneath overlay")
        #if os(iOS)
        n.showFocusRing(true)
        let ring = try XCTUnwrap(n.focusRing, "iOS focusRing installed on canvas layer")
        XCTAssertTrue(ring.superlayer === n.layer)
        let ringBox = try XCTUnwrap(ring.path?.boundingBoxOfPath)
        XCTAssertLessThan(ringBox.minX, 0, "ring extends past left edge")
        XCTAssertGreaterThan(ringBox.maxX, n.bounds.maxX, "ring extends past right edge")
        #else
        n.lookState(focus: true)
        XCTAssertEqual(n.layer?.masksToBounds, false)
        let ring = try XCTUnwrap(n.layer?.sublayers?.first { $0.name == "exact.authoredFocus" } as? CAShapeLayer)
        let ringBox = try XCTUnwrap(ring.path?.boundingBoxOfPath)
        XCTAssertLessThan(ringBox.minX, 0, "ring extends past left edge")
        XCTAssertGreaterThan(ringBox.maxX, n.bounds.maxX, "ring extends past right edge")
        #endif
        let image = try pixels(root)
        XCTAssertEqual(image(CGPoint(x: 42, y: 80)), [255, 255, 255, 255], "overflowing green child stays clipped outside ring")
        XCTAssertEqual(image(CGPoint(x: 48, y: 80)), [255, 0, 0, 255], "outward red focus ring paints unclipped")

        // Removing the focus outline removes clipBox and restores metal + overlay directly onto n in order.
        n.applyStyle(n.presented(["overflow_x": "hidden", "overflow_y": "hidden", "border_radius": 8]))
        XCTAssertNil(n.clipBox)
        XCTAssertTrue(n.clipsToBounds)
        XCTAssertTrue(metal.superview === n, "metal restored directly onto canvas, never into overlay")
        XCTAssertTrue(overlay.superview === n, "overlay restored directly onto canvas")
        let restoredMetal = try XCTUnwrap(n.subviews.firstIndex(where: { $0 === metal }))
        let restoredOverlay = try XCTUnwrap(n.subviews.firstIndex(where: { $0 === overlay }))
        XCTAssertLessThan(restoredMetal, restoredOverlay)
    }

    /// A guest's capture picture (`Capture.web`) is drawn where its page is: inside the clip box
    /// that a rounded `overflow="hidden"` node with an outward focus ring clips in, so never in
    /// its corners.
    func testAGuestsCapturePictureStaysInsideTheClipBox() throws {
        let session = ExactApp.shared.makeSession(label: "guest-picture-clipbox")
        defer { session.destroy() }
        let p = session.presenter
        #if os(iOS)
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 200, height: 200))
        p.viewport.frame = window.bounds
        window.addSubview(p.viewport)
        window.isHidden = false
        defer { window.isHidden = true; p.viewport.removeFromSuperview() }
        #else
        _ = NSApplication.shared
        p.viewport.frame = NSRect(x: 0, y: 0, width: 200, height: 200)
        let window = NSWindow(contentRect: p.viewport.frame, styleMask: [.borderless], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false; window.contentView = p.viewport
        defer { window.close() }
        #endif
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "style": ["background_color": [255, 255, 255, 255]]],
            ["op": "create", "id": 2, "kind": "view", "style": [
                "overflow_x": "hidden", "overflow_y": "hidden", "border_radius": 20,
                "looks": ["focus_visible": ["outline_style": "solid", "outline_width": 4, "outline_color": [255, 0, 0, 255]]],
            ]],
            ["op": "children", "id": 1, "ids": [2]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 200, "h": 200],
            ["op": "frame", "id": 2, "x": 50, "y": 50, "w": 80, "h": 80],
        ]))
        let root = try XCTUnwrap(p.views[1]), node = try XCTUnwrap(p.views[2])
        XCTAssertNotNil(node.clipBox, "the ring leaves the clip to a box")
        defer { Capture.web = [:] }
        #if os(iOS)
        Capture.web[2] = UIGraphicsImageRenderer(size: node.bounds.size).image { context in
            UIColor.blue.setFill(); context.fill(CGRect(origin: .zero, size: node.bounds.size))
        }
        // As the agent's picture does: the guest's picture is drawn into the node's layer.
        Capture.capturing = true
        node.setNeedsDisplay(); node.layer.displayIfNeeded()
        Capture.capturing = false
        #else
        Capture.web[ObjectIdentifier(node)] = NSImage(size: node.bounds.size, flipped: false) { rect in
            NSColor(srgbRed: 0, green: 0, blue: 1, alpha: 1).setFill(); rect.fill(); return true
        }
        #endif
        let image = try pixels(root)
        let inside = image(CGPoint(x: 90, y: 90))
        XCTAssertTrue(inside[0] < 8 && inside[1] < 8 && inside[2] > 247, "the guest's picture shows inside \(inside)")
        // (51, 51) lies outside `border-radius="20px"`'s corner: the root's white.
        XCTAssertEqual(image(CGPoint(x: 51, y: 51)), [255, 255, 255, 255], "the guest's picture stays clipped to border-radius")
    }

    /// A video that clips its overflow in a bevelled box and has an outward focus ring clips in
    /// a box of its own, so the bevel clips its player there; the player moves back onto the
    /// node when the box goes.
    func testAClippedVideosPlayerIsHeldByTheClipBox() throws {
        #if os(macOS)
        _ = NSApplication.shared
        #endif
        let p = Presenter()
        defer { p.reset() }
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "video", "props": ["muted": "true", "paused": "true", "playsinline": "true"], "style": [
                "overflow_x": "hidden", "overflow_y": "hidden", "border_radius": 20, "corner_shape": [0.0, 0.0, 0.0, 0.0],
                "looks": ["focus_visible": ["outline_style": "solid", "outline_width": 2, "outline_color": [255, 0, 0, 255]]],
            ]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 200, "h": 100],
        ]))
        let node = try XCTUnwrap(p.views[1])
        let player = try XCTUnwrap(node.video?.platformView, "the video arm made a player view")
        let box = try XCTUnwrap(node.clipBox, "the ring leaves the clip to a box")
        XCTAssertTrue(player.superview === box, "the bevel clips the player")
        node.applyStyle(node.presented(["overflow_x": "hidden", "overflow_y": "hidden", "border_radius": 20, "corner_shape": [0.0, 0.0, 0.0, 0.0]]))
        XCTAssertNil(node.clipBox)
        XCTAssertTrue(player.superview === node, "the node clips its player again")
    }

    #if os(iOS)
    /// CPU (`Capture.draw`) and then GPU (`Shadow`) captures of one frame of a focused `canvas`
    /// with `overflow="hidden"` and `border-radius` clip its half-transparent readback inside
    /// `clipBox`, composite it once, and keep the outward `focusRing` on `node.layer` unclipped.
    func testMetalCanvasCaptureClipsPictureInsideClipBoxAndKeepsFocusRing() throws {
        try withFocusedCanvas(overflow: ("hidden", "hidden"), readback: [0, 0, 128, 128]) { root in
            func verify(_ image: (CGPoint) -> [UInt8], _ label: String) {
                // Half-transparent blue over the white root once; composited twice, red and green fall to about 64.
                let inside = image(CGPoint(x: 90, y: 90))
                XCTAssertEqual(Double(inside[0]), 127, accuracy: 3, "\(label): readback composited once \(inside)")
                XCTAssertEqual(Double(inside[1]), 127, accuracy: 3, "\(label): readback composited once \(inside)")
                XCTAssertEqual(inside[2...], [255, 255], "\(label): readback over white \(inside)")
                // (51, 51) lies outside `border-radius="20px"`'s corner: the root's white.
                XCTAssertEqual(image(CGPoint(x: 51, y: 51)), [255, 255, 255, 255], "\(label): canvas picture stays clipped to border-radius")
                XCTAssertEqual(image(CGPoint(x: 48, y: 90)), [255, 0, 0, 255], "\(label): outward focusRing paints unclipped")
            }
            // The CPU capture first: what it draws into the canvas's layer is not the GPU capture's to copy.
            verify(try pixels(root), "cpu")
            if let gpu = try gpuPixels(root) { verify(gpu, "gpu after cpu") }
        }
    }

    /// A one-axis clip (`overflow-x="clip"`) is square (CSS Overflow 3 §3.1): both captures keep
    /// the readback in the canvas's corners, as `clipBox` does on screen, despite `border-radius`.
    func testOneAxisClippedMetalCanvasCaptureKeepsSquareCorners() throws {
        try withFocusedCanvas(overflow: ("clip", "visible"), readback: [0, 0, 255, 255]) { root in
            func verify(_ image: (CGPoint) -> [UInt8], _ label: String) {
                XCTAssertEqual(image(CGPoint(x: 51, y: 51)), [0, 0, 255, 255], "\(label): a one-axis clip's corner shows the readback")
                XCTAssertEqual(image(CGPoint(x: 128, y: 128)), [0, 0, 255, 255], "\(label): a one-axis clip's corner shows the readback")
                XCTAssertEqual(image(CGPoint(x: 48, y: 90)), [255, 0, 0, 255], "\(label): outward focusRing paints unclipped")
            }
            verify(try pixels(root), "cpu")
            if let gpu = try gpuPixels(root) { verify(gpu, "gpu after cpu") }
        }
    }

    /// A white 200 by 200 root holding a keyboard-focused `canvas`, 80 by 80 at (50, 50), with
    /// `border-radius="20px"`, the given overflow and a 4px red `:focus-visible` outline, whose
    /// module reads back `rgba` (premultiplied) at every pixel.
    private func withFocusedCanvas(overflow: (x: String, y: String), readback rgba: [UInt8], _ body: (NodeView) throws -> Void) throws {
        precondition(rgba.count == 4 && rgba[0...2].allSatisfy { $0 <= rgba[3] }, "premultiplied RGBA")
        Self.readbackPixel = rgba
        let session = ExactApp.shared.makeSession(label: "canvas-clipbox-capture-ios")
        defer { session.destroy() }
        let m = GpuModule(
            create: { _, _, _, _, _ in 7 }, bind: { _, _, _ in 0 }, render: { _, _, _, _, _ in 0 }, dirty: { _ in 0 }, destroy: { _ in },
            texture: { _, _, _, _, _ in 0 }, textureMetal: nil, sync: { 0 },
            childrenMode: { _ in 0 },
            readback: { _, _, _, _, _, ptr, len in
                // A C function pointer captures nothing: the pixel comes from `readbackPixel`.
                guard let ptr, len >= 4 else { return 0 }
                let rgba = OverflowClipTests.readbackPixel
                for i in stride(from: 0, to: len - 3, by: 4) {
                    (ptr[i], ptr[i + 1], ptr[i + 2], ptr[i + 3]) = (rgba[0], rgba[1], rgba[2], rgba[3])
                }
                return 0
            },
            child: { _, _, _, _, _, _, _, _, _, _, _, _ in 0 }, childrenCount: { _, _ in 0 }, placement: { _, _, _, _ in 0 },
            shader: nil, validateShader: nil, clearShaders: nil, errorLen: { 0 }, errorPtr: { nil },
            wantsInput: nil, input: nil, messages: nil, published: nil, agent: nil, outPtr: nil
        )
        session.surfaceHost.modules[""] = m; session.surfaceHost.attempted = [""]
        m.canvases.add(session.surfaceHost)
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 200, height: 200))
        session.presenter.viewport.frame = window.bounds
        window.addSubview(session.presenter.viewport)
        window.isHidden = false
        defer { window.isHidden = true; session.presenter.viewport.removeFromSuperview() }
        let outlineStyle: [String: Any] = [
            "overflow_x": overflow.x, "overflow_y": overflow.y, "border_radius": 20.0,
            "looks": ["focus_visible": [
                "outline_style": "solid", "outline_width": 4.0,
                "outline_color": [255.0, 0.0, 0.0, 255.0],
            ]],
        ]
        session.presenter.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "style": ["background_color": [255.0, 255.0, 255.0, 255.0]]],
            ["op": "create", "id": 2, "kind": "canvas", "style": outlineStyle],
            ["op": "children", "id": 1, "ids": [2]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 200.0, "h": 200.0],
            ["op": "frame", "id": 2, "x": 50.0, "y": 50.0, "w": 80.0, "h": 80.0],
        ]))
        let root = try XCTUnwrap(session.presenter.views[1])
        let canvas = try XCTUnwrap(session.presenter.views[2])
        let entry = CanvasesHost.Entry(view: canvas, name: "solid", values: Data("[]".utf8))
        entry.id = 7; entry.module = m
        session.surfaceHost.entries[2] = entry
        canvas.showFocusRing(true)
        window.layoutIfNeeded()
        XCTAssertNotNil(canvas.clipBox)
        XCTAssertNotNil(canvas.focusRing)
        try body(root)
    }

    nonisolated(unsafe) private static var readbackPixel: [UInt8] = [0, 0, 0, 0]

    /// The GPU capture (`Shadow`) of `root`; nil where the device has no Metal.
    private func gpuPixels(_ root: NodeView) throws -> ((CGPoint) -> [UInt8])? {
        guard let shadow = Shadow.shared else { return nil }
        let bitmap = try XCTUnwrap(Bitmap.blank(width: 200, height: 200))
        XCTAssertTrue(shadow.render(root, scale: 1, into: bitmap))
        return try sampled(try XCTUnwrap(bitmap.image?.cgImage))
    }
    #endif

    private func hit(_ root: NodeView, _ point: CGPoint) -> AnyObject? {
        #if os(iOS)
        root.hitTest(point, with: nil)
        #else
        root.hitTest(root.convert(point, to: root.superview))
        #endif
    }

    private func pixels(_ root: NodeView) throws -> (CGPoint) -> [UInt8] {
        #if os(iOS)
        let bitmap = try XCTUnwrap(Bitmap.blank(width: 200, height: 200))
        func display(_ view: UIView) { view.layer.displayIfNeeded(); view.subviews.forEach(display) }
        display(root)
        Capture.draw(root, scale: 1, into: bitmap)
        let image = try XCTUnwrap(bitmap.image?.cgImage)
        #else
        let rep = try XCTUnwrap(Capture.picture(of: root, scale: 1))
        let image = try XCTUnwrap(rep.cgImage)
        #endif
        return try sampled(image)
    }

    /// `image`'s premultiplied sRGB RGBA at a point of its 200 by 200 pixels.
    private func sampled(_ image: CGImage) throws -> (CGPoint) -> [UInt8] {
        let context = try XCTUnwrap(CGContext(data: nil, width: 200, height: 200, bitsPerComponent: 8,
            bytesPerRow: 800, space: CGColorSpace(name: CGColorSpace.sRGB)!,
            bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        context.draw(image, in: CGRect(x: 0, y: 0, width: 200, height: 200))
        let data = Data(bytes: context.data!, count: 160_000)
        return { p in Array(data[(Int(p.y) * 200 + Int(p.x)) * 4..<(Int(p.y) * 200 + Int(p.x)) * 4 + 4]) }
    }
}

#if os(iOS)
final class OverflowClipIOSTests: OverflowClipTests {}
#endif
