#if os(iOS)
import UIKit
import XCTest
@testable import ExactKit
@testable import ExactSurfaces

/// A box turned in space (LLP 1077 D8) takes touches where it is drawn, as
/// CSS hit-tests through the 3D projection, and a hidden back face takes
/// none. UIKit carries a point through the plane itself (measured here);
/// the host refuses the hidden back face. UIKit, so a simulator runs it:
///   bun host/apple/build.mjs --test --ios
final class SpaceHitIOSTests: XCTestCase {
    override class func setUp() { super.setUp(); ExactSurfaces.install() } // LLP 1047.001 D4
    private var window: UIWindow!

    /// A 200×200 parent with `perspective: 200px` holding a 100×100 button
    /// at (50, 50) turned about y by `degrees`.
    private func fixture(degrees: Double, axis: [Double] = [0, 1, 0], perspective: Double = 200.0, child: [String: Any] = [:]) throws -> (Presenter, NodeView, NodeView) {
        let p = Presenter()
        window = UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 400))
        p.viewport.frame = window.bounds
        window.addSubview(p.viewport)
        window.makeKeyAndVisible()
        var style: [String: Any] = ["rotate_axis": axis]
        for (k, v) in child { style[k] = v }
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "style": ["perspective": perspective]],
            ["op": "create", "id": 2, "kind": "button", "handlers": ["press"], "style": style],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 200.0, "h": 200.0],
            ["op": "frame", "id": 2, "x": 50.0, "y": 50.0, "w": 100.0, "h": 100.0],
            ["op": "present", "id": 2, "property": "rotate", "x": degrees],
        ]))
        window.layoutIfNeeded() // the perspective's origin follows the laid-out box
        return (p, try XCTUnwrap(p.views[1]), try XCTUnwrap(p.views[2]))
    }

    func testPerAxisScaleHitsAndMapsThroughNegativeAndCollapsedAxes() throws {
        let (p, parent, child) = try fixture(degrees: 0, axis: [0, 0, 1])
        for (x, y) in [(1.0, 0.5), (-1.0, -0.5), (0.0, 0.5), (1.0, 0.0)] {
            p.apply(wireBatch([["op": "present", "id": 2, "property": "scale", "x": x, "y": y]]))
            let rect = child.drawnRect(child.bounds, in: parent)
            XCTAssertEqual(rect.width, 100 * abs(x), accuracy: 1e-6)
            XCTAssertEqual(rect.height, 100 * abs(y), accuracy: 1e-6)
            for y: CGFloat in [60, 80, 100, 120, 140] {
                XCTAssertEqual(parent.hitTest(CGPoint(x: 100, y: y), with: nil) === child, x != 0 && y > 75 && y < 125 && child.scale.y != 0)
            }
            if x != 0 && y != 0 {
                let point = CGPoint(x: 25, y: 80)
                let local = child.local(child.drawnPoint(point))
                XCTAssertEqual(local.x, point.x, accuracy: 1e-6)
                XCTAssertEqual(local.y, point.y, accuracy: 1e-6)
            }
        }
    }

    // Turned 60° about y under a 200 px perspective, the near (left) edge
    // stands at x ≈ 68 and runs y ≈ 36…164; the far (right) edge at x ≈ 121.
    func testATurnedBoxIsHitWhereItIsDrawn() throws {
        let (_, parent, child) = try fixture(degrees: 60)
        XCTAssertTrue(parent.hitTest(CGPoint(x: 75, y: 45), with: nil) === child, "inside the drawn quad, outside the flat frame")
        XCTAssertTrue(parent.hitTest(CGPoint(x: 100, y: 100), with: nil) === child, "the centre")
        XCTAssertFalse(parent.hitTest(CGPoint(x: 140, y: 100), with: nil) === child, "inside the flat frame, beyond the far edge")
        XCTAssertFalse(parent.hitTest(CGPoint(x: 55, y: 100), with: nil) === child, "inside the flat frame, before the near edge")
        // A press inside resolves through the same projection.
        let window = try XCTUnwrap(child.window)
        let inChild = child.local(parent.convert(CGPoint(x: 75, y: 45), to: window))
        XCTAssertTrue(child.bounds.contains(inChild), "\(inChild)")
        // UIKit's conversion carries the plane; the host's own plane (what
        // macOS maps through, and the back-face test) is the same geometry.
        let h = try XCTUnwrap(child.plane)
        for q in [CGPoint(x: 0, y: 0), CGPoint(x: 100, y: 0), CGPoint(x: 30, y: 80), CGPoint(x: 100, y: 100)] {
            let ours = NodeView.map(h, q), uikit = child.convert(q, to: parent)
            XCTAssertEqual(ours.x, uikit.x, accuracy: 1e-3, "\(q)")
            XCTAssertEqual(ours.y, uikit.y, accuracy: 1e-3, "\(q)")
        }
    }

    // Moved 100 px toward the viewer under a 300 px perspective from the
    // top left, a 60 px box at (100, 100) is drawn half again as large at
    // (150, 150)…(240, 240), clear of its frame.
    func testABoxMovedAlongZIsHitWhereItIsDrawn() throws {
        let p = Presenter()
        window = UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 400))
        p.viewport.frame = window.bounds
        window.addSubview(p.viewport)
        window.makeKeyAndVisible()
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "style": ["perspective": 300.0, "perspective_origin": [0.0, 0.0]]],
            ["op": "create", "id": 2, "kind": "button", "handlers": ["press"], "style": ["translate_z": 100.0]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 300.0, "h": 300.0],
            ["op": "frame", "id": 2, "x": 100.0, "y": 100.0, "w": 60.0, "h": 60.0],
        ]))
        window.layoutIfNeeded()
        let parent = try XCTUnwrap(p.views[1]), child = try XCTUnwrap(p.views[2])
        XCTAssertTrue(parent.hitTest(CGPoint(x: 200, y: 200), with: nil) === child)
        XCTAssertTrue(parent.hitTest(CGPoint(x: 235, y: 235), with: nil) === child)
        XCTAssertFalse(parent.hitTest(CGPoint(x: 110, y: 110), with: nil) === child, "its flat frame, where nothing of it is drawn")
        // The perspective about an origin off the holder's anchor, too.
        let h = try XCTUnwrap(child.plane)
        for q in [CGPoint(x: 0, y: 0), CGPoint(x: 60, y: 60)] {
            let ours = NodeView.map(h, q), uikit = child.convert(q, to: parent)
            XCTAssertEqual(ours.x, uikit.x, accuracy: 1e-3, "\(q)")
            XCTAssertEqual(ours.y, uikit.y, accuracy: 1e-3, "\(q)")
        }
        XCTAssertEqual(NodeView.map(h, .zero).x, 150, accuracy: 1e-3)
    }

    // A canvas whose surface placed a 60 pt button 50 pt in, inside a box
    // translated 100 pt: the button is drawn at (150, 50)…(210, 110). UIKit
    // carries the ancestor's transform; the placement composes with it for
    // the hit, a point in the button and the agent's box.
    func testACanvasPlacedChildInsideATranslatedBoxResolvesWhereDrawn() throws {
        let session = ExactApp.shared.makeSession(label: "placed-in-translated")
        defer { session.destroy() }
        let p = session.presenter
        window = UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 400))
        p.viewport.frame = window.bounds
        window.addSubview(p.viewport)
        window.makeKeyAndVisible()
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "canvas"],
            ["op": "create", "id": 3, "kind": "button", "handlers": ["press"]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "children", "id": 2, "ids": [3]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 300.0, "h": 300.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 200.0, "h": 200.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 60.0, "h": 60.0],
            ["op": "present", "id": 1, "property": "translate", "x": 100.0, "y": 0.0],
        ]))
        window.layoutIfNeeded()
        let box = try XCTUnwrap(p.views[1]), button = try XCTUnwrap(p.views[3])
        button.placement = [1, 0, 50, 0, 1, 50, 0, 0, 1, 0]
        button.alpha = 0
        let sup = try XCTUnwrap(box.superview)
        XCTAssertTrue(box.hitTest(sup.convert(CGPoint(x: 180, y: 80), to: box), with: nil) === button, "where it is drawn")
        XCTAssertFalse(box.hitTest(sup.convert(CGPoint(x: 80, y: 80), to: box), with: nil) === button, "placed, but not translated")
        // A point that misses every placed child is the canvas's, unless the
        // canvas lets the touch through (Grok's batch 2 review).
        let canvas = try XCTUnwrap(p.views[2])
        XCTAssertTrue(box.hitTest(sup.convert(CGPoint(x: 180, y: 150), to: box), with: nil) === canvas)
        canvas.applyStyle(["pointer_events": "none"])
        XCTAssertFalse(box.hitTest(sup.convert(CGPoint(x: 180, y: 150), to: box), with: nil) === canvas, "pointer-events: none")
        XCTAssertTrue(box.hitTest(sup.convert(CGPoint(x: 180, y: 80), to: box), with: nil) === button, "its placed child still takes it")
        canvas.applyStyle([:])
        let inButton = button.local(sup.convert(CGPoint(x: 180, y: 80), to: nil))
        XCTAssertEqual(inButton.x, 30, accuracy: 1e-6)
        XCTAssertEqual(inButton.y, 30, accuracy: 1e-6)
        let seen = Agent(session: session).box(button)
        let expected = sup.convert(CGPoint(x: 150, y: 50), to: p.viewport)
        XCTAssertEqual(seen.minX, expected.x - p.viewport.contentOffset.x, accuracy: 1e-6)
        XCTAssertEqual(seen.minY, expected.y - p.viewport.contentOffset.y, accuracy: 1e-6)
        XCTAssertEqual(seen.width, 60, accuracy: 1e-6)
        XCTAssertEqual(seen.height, 60, accuracy: 1e-6)
    }

    func testAHiddenBackFaceTakesNoHit() throws {
        let (_, parent, child) = try fixture(degrees: 150, child: ["backface_visibility": "hidden"])
        XCTAssertFalse(parent.hitTest(CGPoint(x: 100, y: 100), with: nil) === child)
        let (_, shown, back) = try fixture(degrees: 150)
        XCTAssertTrue(shown.hitTest(CGPoint(x: 100, y: 100), with: nil) === back, "a visible back face is hit")
        let (_, front, face) = try fixture(degrees: 30, child: ["backface_visibility": "hidden"])
        XCTAssertTrue(front.hitTest(CGPoint(x: 100, y: 100), with: nil) === face, "a hidden back face turned toward the viewer is hit")
    }

    // `transform="skewX(20deg)"` about the top left (LLP 1055.000 D5): the
    // button is drawn as the parallelogram (50, 50), (150, 50), (186.4, 150),
    // (86.4, 150), and is hit there; a singular list is hit nowhere.
    func testASkewedBoxIsHitWhereItIsDrawn() throws {
        let shear = tan(20 * Double.pi / 180)
        let (p, parent, child) = try fixture(degrees: 0, axis: [0, 0, 1], child: ["transform": [1, 0, shear, 1, 0, 0], "transform_origin": [0.0, 0.0]])
        XCTAssertTrue(parent.hitTest(CGPoint(x: 175, y: 130), with: nil) === child, "inside the parallelogram by its slanted edge")
        XCTAssertFalse(parent.hitTest(CGPoint(x: 55, y: 140), with: nil) === child, "inside the upright box, outside the parallelogram")
        let window = try XCTUnwrap(child.window)
        XCTAssertTrue(child.pressInside(at: parent.convert(CGPoint(x: 175, y: 130), to: window)))
        XCTAssertFalse(child.pressInside(at: parent.convert(CGPoint(x: 55, y: 140), to: window)))
        XCTAssertEqual(child.drawnRect(child.bounds, in: parent).width, 100 + 100 * shear, accuracy: 1e-6)
        p.apply(wireBatch([["op": "style", "id": 2, "style": ["rotate_axis": [0, 0, 1], "transform": [0, 0, 0, 0, 0, 0]]]]))
        for point in [CGPoint(x: 100, y: 100), CGPoint(x: 50, y: 50), CGPoint(x: 0, y: 0)] {
            XCTAssertFalse(parent.hitTest(point, with: nil) === child, "\(point)")
        }
    }

    // A `transform` list composes after `translate`, `rotate` and `scale`
    // about a `transform-origin` off the centre, to the matrix Chrome gives
    // the same box (`host/web/tests/box-transform.test.mjs`, "composed"):
    // here about UIKit's anchor, the centre.
    func testATransformListComposesAfterTheIndividualTransforms() throws {
        let t = tan(-3 * Double.pi / 180)
        let list: [Double] = [1, 0, 1.06 * t, 1.06, 5 - 4.24 * t, -4.24]
        let p = Presenter()
        window = UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 400))
        p.viewport.frame = window.bounds
        window.addSubview(p.viewport)
        window.makeKeyAndVisible()
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "style": ["transform": list, "transform_origin": [25.0, 10.0]]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 60.0, "y": 100.0, "w": 100.0, "h": 40.0],
            ["op": "present", "id": 1, "property": "translate", "x": 12.0, "y": -8.0],
            ["op": "present", "id": 1, "property": "rotate", "x": 15.0],
            ["op": "present", "id": 1, "property": "scale", "x": 1.2, "y": 0.8],
        ]))
        let m = try XCTUnwrap(p.views[1]).transform
        for (got, want) in zip([m.a, m.b, m.c, m.d, m.tx, m.ty], [1.15911, 0.31058, -0.28387, 0.80185, 20.07011, -3.87141]) {
            XCTAssertEqual(got, want, accuracy: 1e-5)
        }
    }

    // `transform-box="content-box"` resolves `transform-origin` against the kernel
    // content box (20 px left padding shifts `0 0` to `(20, 0)` so `skewY(45deg)`
    // lifts the top-left edge from y=200 to y=180, matching Chrome's `content-skew`).
    func testContentBoxTransformOriginAppliesToDrawHitAndPress() throws {
        let p = Presenter()
        window = UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 400))
        p.viewport.frame = window.bounds
        window.addSubview(p.viewport)
        window.makeKeyAndVisible()
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "button", "handlers": ["press"], "style": [
                "transform_box": "content-box",
                "transform_origin": [0.0, 0.0],
                "transform": [1.0, 1.0, 0.0, 1.0, 0.0, 0.0],
            ]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 400.0],
            ["op": "fieldContent", "id": 2, "rect": [20.0, 0.0, 80.0, 40.0]],
            ["op": "frame", "id": 2, "x": 0.0, "y": 200.0, "w": 100.0, "h": 40.0],
        ]))
        let parent = try XCTUnwrap(p.views[1]), child = try XCTUnwrap(p.views[2])
        let win = try XCTUnwrap(child.window)
        XCTAssertEqual(child.drawnRect(child.bounds, in: parent).minY, 180, accuracy: 1e-4)
        XCTAssertTrue(parent.hitTest(CGPoint(x: 5, y: 190), with: nil) === child)
        XCTAssertTrue(child.pressInside(at: parent.convert(CGPoint(x: 5, y: 190), to: win)))
        XCTAssertFalse(parent.hitTest(CGPoint(x: 5, y: 235), with: nil) === child)
        p.apply(wireBatch([["op": "fieldContent", "id": 2, "rect": [0.0, 0.0, 100.0, 40.0]]]))
        XCTAssertEqual(child.drawnRect(child.bounds, in: parent).minY, 200, accuracy: 1e-4)

        // Native `input` with percentage padding resolves `transform-box="content-box"`
        // from the kernel's published content box rather than numeric padding rows.
        p.apply(wireBatch([
            ["op": "create", "id": 3, "kind": "input", "props": ["value": "a"], "style": [
                "padding_left": ["pct": 10.0],
                "transform_box": "content-box",
                "transform_origin": [0.0, 0.0],
                "transform": [1.0, 1.0, 0.0, 1.0, 0.0, 0.0],
            ]],
            ["op": "children", "id": 1, "ids": [2, 3]],
            ["op": "fieldContent", "id": 3, "rect": [20.0, 0.0, 80.0, 40.0]],
            ["op": "frame", "id": 3, "x": 0.0, "y": 200.0, "w": 100.0, "h": 40.0],
        ]))
        let input = try XCTUnwrap(p.views[3])
        XCTAssertTrue(input.isNativeTextControl)
        XCTAssertEqual(input.drawnRect(input.bounds, in: parent).minY, 180, accuracy: 1e-4)
        let fieldHit = parent.hitTest(CGPoint(x: 5, y: 190), with: nil)
        XCTAssertTrue(fieldHit === input || fieldHit?.isDescendant(of: input) == true)
        let missed = parent.hitTest(CGPoint(x: 5, y: 235), with: nil)
        XCTAssertFalse(missed === input || missed?.isDescendant(of: input) == true)
    }

    // `spaceTransform(..., list:)` composes a sheared list in 3D, and a singular
    // list takes neither `hitTest` nor `pressInside` in 3D or 2D even when
    // `layer.position` lies inside `bounds`.
    func testSpaceTransformWithShearedAndSingularList() throws {
        let shear = tan(20 * Double.pi / 180)
        let p = Presenter()
        window = UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 400))
        p.viewport.frame = window.bounds
        window.addSubview(p.viewport)
        window.makeKeyAndVisible()
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "style": ["perspective": 200.0]],
            ["op": "create", "id": 2, "kind": "button", "handlers": ["press"], "style": [
                "rotate_axis": [0.0, 1.0, 0.0],
                "transform_origin": [0.0, 0.0],
                "transform": [1.0, 0.0, shear, 1.0, 0.0, 0.0],
            ]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 300.0, "h": 300.0],
            ["op": "frame", "id": 2, "x": 10.0, "y": 10.0, "w": 100.0, "h": 100.0],
            ["op": "present", "id": 2, "property": "rotate", "x": 30.0],
        ]))
        window.layoutIfNeeded()
        let parent = try XCTUnwrap(p.views[1]), child = try XCTUnwrap(p.views[2])
        let win = try XCTUnwrap(child.window)
        XCTAssertTrue(child.standsInSpace)
        XCTAssertFalse(CATransform3DIsAffine(child.layer.transform))
        let h = try XCTUnwrap(child.plane)
        let inside = NodeView.map(h, CGPoint(x: 90, y: 90))
        let outside = NodeView.map(h, CGPoint(x: -15, y: 90))
        XCTAssertTrue(parent.hitTest(inside, with: nil) === child)
        XCTAssertTrue(child.pressInside(at: parent.convert(inside, to: win)))
        XCTAssertFalse(parent.hitTest(outside, with: nil) === child)
        XCTAssertFalse(child.pressInside(at: parent.convert(outside, to: win)))

        // Singular list with 3D rotation at (10, 10, 100, 100) where layer.position=(60, 60) is inside bounds.
        p.apply(wireBatch([["op": "style", "id": 2, "style": ["rotate_axis": [0.0, 1.0, 0.0], "transform": [0, 0, 0, 0, 0, 0]]]]))
        for pt in [CGPoint(x: 0, y: 0), CGPoint(x: 60, y: 60), CGPoint(x: 150, y: 150)] {
            XCTAssertFalse(parent.hitTest(pt, with: nil) === child, "3D rotate singular hit \(pt)")
            XCTAssertFalse(child.pressInside(at: parent.convert(pt, to: win)), "3D rotate singular pressInside \(pt)")
        }

        // Singular list with translate_z=10.
        p.apply(wireBatch([
            ["op": "present", "id": 2, "property": "rotate", "x": 0.0],
            ["op": "style", "id": 2, "style": ["translate_z": 10.0, "transform": [0, 0, 0, 0, 0, 0]]],
        ]))
        for pt in [CGPoint(x: 0, y: 0), CGPoint(x: 60, y: 60), CGPoint(x: 150, y: 150)] {
            XCTAssertFalse(parent.hitTest(pt, with: nil) === child, "translate_z singular hit \(pt)")
            XCTAssertFalse(child.pressInside(at: parent.convert(pt, to: win)), "translate_z singular pressInside \(pt)")
        }

        // 2D singular list at (0, 0, 100, 100) must also fail pressInside everywhere.
        p.apply(wireBatch([
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 100.0, "h": 100.0],
            ["op": "style", "id": 2, "style": ["transform": [0, 0, 0, 0, 0, 0]]],
        ]))
        for pt in [CGPoint(x: 0, y: 0), CGPoint(x: 50, y: 50), CGPoint(x: 150, y: 150)] {
            XCTAssertFalse(parent.hitTest(pt, with: nil) === child, "2D singular hit \(pt)")
            XCTAssertFalse(child.pressInside(at: parent.convert(pt, to: win)), "2D singular pressInside \(pt)")
        }

        // A child under a singular ancestor must also fail pressInside everywhere.
        p.apply(wireBatch([
            ["op": "create", "id": 3, "kind": "button", "handlers": ["press"]],
            ["op": "children", "id": 2, "ids": [3]],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 50.0, "h": 50.0],
        ]))
        let grand = try XCTUnwrap(p.views[3])
        XCTAssertFalse(grand.pressInside(at: parent.convert(CGPoint(x: 25, y: 25), to: win)), "singular ancestor pressInside")
    }

    func testAnUnturnedBoxIsUnchanged() throws {
        let (_, parent, child) = try fixture(degrees: 0)
        XCTAssertTrue(parent.hitTest(CGPoint(x: 55, y: 55), with: nil) === child)
        XCTAssertTrue(parent.hitTest(CGPoint(x: 145, y: 145), with: nil) === child)
        XCTAssertFalse(parent.hitTest(CGPoint(x: 45, y: 100), with: nil) === child)
        // A 2D turn stays UIKit's.
        let (_, flat, turned) = try fixture(degrees: 45, axis: [0, 0, 1])
        XCTAssertTrue(flat.hitTest(CGPoint(x: 100, y: 35), with: nil) === turned, "a 45° diamond's top corner")
        XCTAssertFalse(flat.hitTest(CGPoint(x: 55, y: 55), with: nil) === turned, "the flat frame's corner")
    }

    func testReflectedBoxAndExtremeScalesWithHiddenBackface() throws {
        // 3D `translate_z` + 2D reflection keeps front face under `backface-visibility: hidden`.
        let (p, parent, child) = try fixture(degrees: 0, child: [
            "translate_z": 10.0,
            "backface_visibility": "hidden",
            "transform": [-1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
        ])
        XCTAssertFalse(child.hidesBack(), "2D reflection with translate_z stays front-facing")
        XCTAssertTrue(parent.hitTest(CGPoint(x: 100, y: 100), with: nil) === child)

        // 3D `rotateY(180deg)` + 2D reflection stays back-facing.
        p.apply(wireBatch([["op": "present", "id": 2, "property": "rotate", "x": 180.0]]))
        XCTAssertTrue(child.hidesBack(), "rotateY(180deg) + 2D reflection is back-facing")
        XCTAssertFalse(parent.hitTest(CGPoint(x: 100, y: 100), with: nil) === child)

        // Scale-relative invertibility accepts `scale(5e-7)` and rejects singular / edge-on matrices.
        XCTAssertNotNil(NodeView.invert([5e-7, 0, 50, 0, 5e-7, 50, 0, 0, 1]))
        XCTAssertNil(NodeView.invert([1, 2, 0, 2, 4, 0, 0, 0, 1]))
        XCTAssertNil(NodeView.invert([6.123233995736766e-17, 0, 50, 0, 1, 0, 0, 0, 1]))
    }

    /// Subpixel `perspective` (`< 1px`) uses `1px` (CSS Transforms 2 §4.1),
    /// and an outer `svg` viewport keeps its `transform` for drawing and hits.
    func testSubpixelPerspectiveClampsToOnePixelAndOuterSvgAppliesTransform() throws {
        let (_, perspParent, perspChild) = try fixture(
            degrees: 0,
            perspective: 0.5,
            child: ["translate_z": -1.0]
        )
        // `d` clamped to 1px -> `w = 2` -> x = 75..125 (unclamped `0.5` would give 83.33..116.67).
        XCTAssertTrue(perspParent.hitTest(CGPoint(x: 78, y: 100), with: nil) === perspChild)
        XCTAssertFalse(perspParent.hitTest(CGPoint(x: 70, y: 100), with: nil) === perspChild)

        let p = Presenter()
        p.root.frame = CGRect(x: 0, y: 0, width: 240, height: 100)
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "style": [:]],
            ["op": "create", "id": 2, "kind": "svg", "style": [
                "transform_origin": [0.0, 0.0],
                "transform": [1.0, 0.0, 0.0, 1.0, 120.0, 0.0],
            ]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 240.0, "h": 100.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 50.0, "h": 50.0],
        ]))
        let parent = try XCTUnwrap(p.views[1])
        let svg = try XCTUnwrap(p.views[2])
        XCTAssertEqual(svg.layer.transform.m41, 120, accuracy: 0.01)
        XCTAssertTrue(parent.hitTest(CGPoint(x: 145, y: 25), with: nil) === svg)
        XCTAssertFalse(parent.hitTest(CGPoint(x: 25, y: 25), with: nil) === svg)
    }
}
#endif
