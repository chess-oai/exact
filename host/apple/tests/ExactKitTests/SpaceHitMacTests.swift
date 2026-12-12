#if os(macOS)
import AppKit
import XCTest
@testable import ExactKit
@testable import ExactSurfaces

/// A transformed box takes the mouse where it is drawn, as CSS hit-tests
/// through the transform — 2D, or in space (LLP 1077 D8), where a hidden back
/// face takes none.
/// AppKit's own geometry places every box at its frame, so the host maps the
/// point through the box's plane (`SpaceTransform.swift`).
final class SpaceHitMacTests: XCTestCase {
    override class func setUp() { super.setUp(); ExactSurfaces.install() } // LLP 1047.001 D4
    private var window: NSWindow?
    override func tearDown() { window?.close(); window = nil }

    /// A parent with `perspective` holding a button, turned or moved in z.
    private func fixture(parent: [String: Any] = ["perspective": 200.0], size: Double = 200, child: [String: Any], frame: [Double] = [50, 50, 100, 100], degrees: Double = 0, present: [[String: Any]] = []) -> (Presenter, NodeView, NodeView) {
        _ = NSApplication.shared
        let p = Presenter()
        p.viewport.frame = NSRect(x: 0, y: 0, width: 400, height: 400)
        let window = NSWindow(contentRect: p.viewport.frame, styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = p.viewport
        self.window = window
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "style": parent],
            ["op": "create", "id": 2, "kind": "button", "handlers": ["press"], "style": child],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": size, "h": size],
            ["op": "frame", "id": 2, "x": frame[0], "y": frame[1], "w": frame[2], "h": frame[3]],
            ["op": "present", "id": 2, "property": "rotate", "x": degrees],
        ] + present))
        // A laid-out window: AppKit rewrites layer geometry as it lays out,
        // and the host puts the transform and perspective back (`layout()`).
        p.viewport.layoutSubtreeIfNeeded()
        return (p, p.views[1]!, p.views[2]!)
    }

    func testPerAxisScaleHitsAndMapsThroughNegativeAndCollapsedAxes() throws {
        let (p, parent, child) = fixture(parent: [:], child: [:])
        for (x, y) in [(1.0, 0.5), (-1.0, -0.5), (0.0, 0.5), (1.0, 0.0)] {
            p.apply(wireBatch([["op": "present", "id": 2, "property": "scale", "x": x, "y": y]]))
            let rect = child.drawnRect(child.bounds, in: parent)
            XCTAssertEqual(rect.width, 100 * abs(x), accuracy: 1e-6)
            XCTAssertEqual(rect.height, 100 * abs(y), accuracy: 1e-6)
            for y: CGFloat in [60, 80, 100, 120, 140] {
                XCTAssertEqual(hit(parent, 100, y) === child, x != 0 && y > 75 && y < 125 && child.scale.y != 0)
            }
            if x != 0 && y != 0 {
                let point = CGPoint(x: 25, y: 80)
                let local = child.local(child.drawnPoint(point))
                XCTAssertEqual(local.x, point.x, accuracy: 1e-6)
                XCTAssertEqual(local.y, point.y, accuracy: 1e-6)
            }
        }
    }

    func testAnAnimatedAxisUsesTheStaticSpatialTransform() {
        let (p, _, child) = fixture(parent: [:], child: [:], frame: [50, 50, 120, 60],
            present: [["op": "present", "id": 2, "property": "rotate", "x": -45.0, "y": 1.0, "w": 0.0, "h": 0.0]])
        XCTAssertTrue(child.standsInSpace)
        XCTAssertEqual(child.layer!.transform.m22, sqrt(0.5), accuracy: 1e-6)
        XCTAssertEqual(child.layer!.transform.m11, 1, accuracy: 1e-6)
        p.apply(wireBatch([["op": "present", "id": 2, "property": "rotate", "x": -90.0, "y": 1.0, "w": 0.0, "h": 0.0]]))
        XCTAssertEqual(child.layer!.transform.m22, 0, accuracy: 1e-6)
    }

    /// `transform="skewX(20deg)"` about the top left (LLP 1055.000 D5): the
    /// button is drawn as the parallelogram (50, 50), (150, 50), (186.4, 150),
    /// (86.4, 150), and the mouse finds it there; a singular list nowhere.
    func testASkewedBoxIsHitWhereItIsDrawn() {
        let shear = tan(20 * Double.pi / 180)
        let (p, parent, child) = fixture(parent: [:], child: ["transform": [1, 0, shear, 1, 0, 0], "transform_origin": [0.0, 0.0]])
        XCTAssertTrue(hit(parent, 175, 130) === child, "inside the parallelogram by its slanted edge")
        XCTAssertFalse(hit(parent, 55, 140) === child, "inside the upright box, outside the parallelogram")
        XCTAssertTrue(child.pressInside(parent.convert(NSPoint(x: 175, y: 130), to: nil)))
        XCTAssertFalse(child.pressInside(parent.convert(NSPoint(x: 55, y: 140), to: nil)))
        XCTAssertEqual(child.drawnRect(child.bounds, in: parent).width, 100 + 100 * shear, accuracy: 1e-6)
        p.apply(wireBatch([["op": "style", "id": 2, "style": ["transform": [0, 0, 0, 0, 0, 0]]]]))
        p.viewport.layoutSubtreeIfNeeded()
        for (x, y): (CGFloat, CGFloat) in [(100, 100), (50, 50), (60, 140)] {
            XCTAssertFalse(hit(parent, x, y) === child, "(\(x), \(y))")
        }
    }

    /// A `transform` list composes after `translate`, `rotate` and `scale`
    /// about a `transform-origin` off the centre, to the matrix Chrome gives
    /// the same box (`host/web/tests/box-transform.test.mjs`, "composed"):
    /// on the layer, about AppKit's anchor, the top left.
    func testATransformListComposesAfterTheIndividualTransforms() {
        let t = tan(-3 * Double.pi / 180)
        let list: [Double] = [1, 0, 1.06 * t, 1.06, 5 - 4.24 * t, -4.24]
        let (_, _, child) = fixture(parent: [:], child: ["transform": list, "transform_origin": [25.0, 10.0]], frame: [60, 100, 100, 40], degrees: 15,
            present: [["op": "present", "id": 2, "property": "translate", "x": 12.0, "y": -8.0],
                      ["op": "present", "id": 2, "property": "scale", "x": 1.2, "y": 0.8]])
        let m = child.layer!.affineTransform()
        for (got, want) in zip([m.a, m.b, m.c, m.d, m.tx, m.ty], [1.15911, 0.31058, -0.28387, 0.80185, 17.79196, -15.43758]) {
            XCTAssertEqual(got, want, accuracy: 1e-5)
        }
    }

    /// A view that cannot shear keeps the list's translation, rotation and
    /// scale: `translate · rotate · skewX · scale` less its skew.
    func testUprightDropsOnlyTheShear() {
        let tr = CGAffineTransform(translationX: 5, y: -4).rotated(by: .pi / 6)
        let m = CGAffineTransform(a: 1, b: 0, c: tan(.pi / 9), d: 1, tx: 0, ty: 0).concatenating(tr).scaledBy(x: 2, y: 3)
        let got = NodeView.upright(m), want = tr.scaledBy(x: 2, y: 3)
        for (g, w) in zip([got.a, got.b, got.c, got.d, got.tx, got.ty], [want.a, want.b, want.c, want.d, want.tx, want.ty]) {
            XCTAssertEqual(g, w, accuracy: 1e-9)
        }
        // Pure skewY keeps axis scales and translation without introducing a rotation.
        let skewY = NodeView.upright(CGAffineTransform(a: 1, b: tan(.pi / 9), c: 0, d: 1, tx: 80, ty: 0))
        XCTAssertEqual(skewY, CGAffineTransform(translationX: 80, y: 0))
        XCTAssertEqual(NodeView.upright(CGAffineTransform(a: 1, b: 2, c: 2, d: 4, tx: 10, ty: 20)), CGAffineTransform(a: 0, b: 0, c: 0, d: 0, tx: 0, ty: 0))
        XCTAssertEqual(NodeView.upright(CGAffineTransform(a: 0, b: 0, c: 0, d: 0, tx: 0, ty: 0)), CGAffineTransform(a: 0, b: 0, c: 0, d: 0, tx: 0, ty: 0))
    }

    /// `transform-box="content-box"` resolves `transform-origin` against the kernel
    /// content box (20 px left padding shifts `0 0` to `(20, 0)` so `skewY(45deg)`
    /// lifts the top-left edge from y=200 to y=180, matching Chrome's `content-skew`).
    func testContentBoxTransformOriginAppliesToDrawHitAndPress() {
        let (p, parent, child) = fixture(parent: [:], size: 400, child: [
            "transform_box": "content-box",
            "transform_origin": [0.0, 0.0],
            "transform": [1.0, 1.0, 0.0, 1.0, 0.0, 0.0],
        ], frame: [0, 200, 100, 40])
        p.apply(wireBatch([["op": "fieldContent", "id": 2, "rect": [20.0, 0.0, 80.0, 40.0]]]))
        p.viewport.layoutSubtreeIfNeeded()
        XCTAssertEqual(child.drawnRect(child.bounds, in: parent).minY, 180, accuracy: 1e-4)
        XCTAssertTrue(hit(parent, 5, 190) === child)
        XCTAssertTrue(child.pressInside(parent.convert(NSPoint(x: 5, y: 190), to: nil)))
        XCTAssertFalse(hit(parent, 5, 235) === child)
        p.apply(wireBatch([["op": "fieldContent", "id": 2, "rect": [0.0, 0.0, 100.0, 40.0]]]))
        p.viewport.layoutSubtreeIfNeeded()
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
        p.viewport.layoutSubtreeIfNeeded()
        let input = p.views[3]!
        XCTAssertTrue(input.isNativeTextControl)
        XCTAssertEqual(input.drawnRect(input.bounds, in: parent).minY, 180, accuracy: 1e-4)
        let fieldHit = hit(parent, 5, 190)
        XCTAssertTrue(fieldHit === input || fieldHit?.isDescendant(of: input) == true)
        let missed = hit(parent, 5, 235)
        XCTAssertFalse(missed === input || missed?.isDescendant(of: input) == true)
    }

    /// Only a box with a `transform` list reads `transform-box`: without one,
    /// `translate="50% 0"` moves a box with 20 px left padding half its
    /// border box; with one, half its content box.
    func testTransformBoxTakesTheContentBoxOnlyWithAList() {
        let (p, parent, child) = fixture(parent: [:], size: 400, child: ["transform_box": "content-box"], frame: [0, 200, 100, 40], present: [
            ["op": "present", "id": 2, "property": "translate", "x": 0.0, "y": 0.0, "w": 50.0, "h": 0.0],
            ["op": "fieldContent", "id": 2, "rect": [20.0, 0.0, 80.0, 40.0]],
        ])
        XCTAssertEqual(child.drawnRect(child.bounds, in: parent).minX, 50, accuracy: 1e-4)
        p.apply(wireBatch([["op": "style", "id": 2, "style": ["transform_box": "content-box", "transform": [1.0, 0.0, 0.0, 1.0, 0.0, 0.0]]]]))
        p.viewport.layoutSubtreeIfNeeded()
        XCTAssertEqual(child.drawnRect(child.bounds, in: parent).minX, 40, accuracy: 1e-4)
    }

    /// A legacy scrollbar's gutter is outside the content box `transform-box`
    /// resolves against, as layout takes it (CSS Overflow 3 §3.2): about
    /// `100% 0`, `skewY(45deg)` turns about the gutter's edge, not the border's.
    func testAScrollersContentTransformBoxLeavesOutItsScrollbarGutter() throws {
        let (p, _, _) = fixture(parent: [:], size: 400, child: [:])
        p.apply(wireBatch([
            ["op": "create", "id": 3, "kind": "view", "style": [
                "overflow_y": "auto",
                "transform_box": "content-box",
                "transform_origin": [["pct": 100.0], 0.0],
                "transform": [1.0, 1.0, 0.0, 1.0, 0.0, 0.0],
            ]],
            ["op": "children", "id": 1, "ids": [2, 3]],
            ["op": "frame", "id": 3, "x": 200.0, "y": 0.0, "w": 100.0, "h": 100.0],
            ["op": "content", "id": 3, "w": 100.0, "h": 400.0],
        ]))
        let scroller = try XCTUnwrap(p.views[3]), scroll = try XCTUnwrap(scroller.scroll)
        scroll.scrollerStyle = .overlay
        p.viewport.layoutSubtreeIfNeeded()
        scroll.tile()
        XCTAssertEqual(scroller.layer!.affineTransform().ty, -100, accuracy: 1e-4, "overlay scrollbars take no gutter")
        scroll.scrollerStyle = .legacy
        p.viewport.layoutSubtreeIfNeeded()
        scroll.tile()
        let gutter = scroll.reported.right
        XCTAssertGreaterThan(gutter, 0)
        XCTAssertEqual(scroller.layer!.affineTransform().ty, -(100 - gutter), accuracy: 1e-4)
    }

    /// `spaceTransform(..., list:)` composes a sheared list in 3D, and a singular
    /// list takes neither `hitTest` nor `pressInside` in 3D or 2D.
    func testSpaceTransformWithShearedAndSingularList() throws {
        let shear = tan(20 * Double.pi / 180)
        let (p, parent, child) = fixture(size: 300, child: [
            "rotate_axis": [0.0, 1.0, 0.0],
            "transform_origin": [0.0, 0.0],
            "transform": [1.0, 0.0, shear, 1.0, 0.0, 0.0],
        ], frame: [10, 10, 100, 100], degrees: 30)
        XCTAssertTrue(child.standsInSpace)
        XCTAssertFalse(CATransform3DIsAffine(try XCTUnwrap(child.layer).transform))
        let h = try XCTUnwrap(child.plane)
        let inside = NodeView.map(h, CGPoint(x: 90, y: 90))
        let outside = NodeView.map(h, CGPoint(x: -15, y: 90))
        XCTAssertTrue(hit(parent, inside.x, inside.y) === child)
        XCTAssertTrue(child.pressInside(parent.convert(inside, to: nil)))
        XCTAssertFalse(hit(parent, outside.x, outside.y) === child)
        XCTAssertFalse(child.pressInside(parent.convert(outside, to: nil)))

        p.apply(wireBatch([["op": "style", "id": 2, "style": ["rotate_axis": [0.0, 1.0, 0.0], "transform": [0, 0, 0, 0, 0, 0]]]]))
        p.viewport.layoutSubtreeIfNeeded()
        for pt in [NSPoint(x: 0, y: 0), NSPoint(x: 60, y: 60), NSPoint(x: 150, y: 150)] {
            XCTAssertFalse(hit(parent, pt.x, pt.y) === child, "3D singular hit \(pt)")
            XCTAssertFalse(child.pressInside(parent.convert(pt, to: nil)), "3D singular pressInside \(pt)")
        }
        p.apply(wireBatch([
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 100.0, "h": 100.0],
            ["op": "present", "id": 2, "property": "rotate", "x": 0.0],
            ["op": "style", "id": 2, "style": ["transform": [0, 0, 0, 0, 0, 0]]],
        ]))
        p.viewport.layoutSubtreeIfNeeded()
        for pt in [NSPoint(x: 0, y: 0), NSPoint(x: 50, y: 50), NSPoint(x: 150, y: 150)] {
            XCTAssertFalse(hit(parent, pt.x, pt.y) === child, "2D singular hit \(pt)")
            XCTAssertFalse(child.pressInside(parent.convert(pt, to: nil)), "2D singular pressInside \(pt)")
        }
    }

    /// A press folds into `scale`, before the list: its scale about the
    /// origin, carried through the list's matrix, is the pressed model, so a
    /// list that translates keeps its place under a press.
    func testAPressScalesThroughTheTransformList() {
        let m = CGAffineTransform(a: 1, b: 0, c: 0.36, d: 1, tx: 30, ty: -10), o = CGPoint(x: 25, y: 10), k: CGFloat = 0.9
        func model(_ s: CGFloat) -> CGAffineTransform {
            CGAffineTransform(translationX: -o.x, y: -o.y).concatenating(m).concatenating(CGAffineTransform(scaleX: s, y: s))
                .concatenating(CGAffineTransform(translationX: o.x, y: o.y))
        }
        let pressed = NodeView.pressScale(k, about: o, through: m).concatenating(model(1)), want = model(k)
        for (got, expected) in zip([pressed.a, pressed.b, pressed.c, pressed.d, pressed.tx, pressed.ty], [want.a, want.b, want.c, want.d, want.tx, want.ty]) {
            XCTAssertEqual(got, expected, accuracy: 1e-9)
        }
        XCTAssertEqual(NodeView.pressScale(k, about: o, through: .identity),
                       CGAffineTransform(translationX: o.x, y: o.y).scaledBy(x: k, y: k).translatedBy(x: -o.x, y: -o.y))
    }

    /// What the mouse finds at a point in the parent's coordinates.
    private func hit(_ parent: NodeView, _ x: CGFloat, _ y: CGFloat) -> NSView? {
        parent.hitTest(parent.superview!.convert(NSPoint(x: x, y: y), from: parent))
    }

    func testPlainBoundsRejectionPreservesOverflowAndClipping() {
        let (_, parent, child) = fixture(parent: [:], size: 100, child: [:], frame: [120, 10, 40, 40])
        XCTAssertTrue(hit(parent, 130, 20) === child, "an unclipped parent's child can extend beyond its frame")
        XCTAssertNil(child.hitTest(NSPoint(x: 170, y: 20)), "a plain leaf has no hit outside its frame")
        XCTAssertTrue(child.hitTest(NSPoint(x: 130, y: 20)) === child)
        parent.clipsToBounds = true
        XCTAssertNil(hit(parent, 130, 20), "a clipped box excludes its overflowing child")
        parent.clipsToBounds = false
        XCTAssertTrue(hit(parent, 130, 20) === child, "removing clipping restores the child's hit")
    }

    // Turned 60° about y under a 200 px perspective, the near (left) edge
    // stands at x ≈ 68 and runs y ≈ 36…164; the far (right) edge at x ≈ 121.
    func testATurnedBoxIsHitWhereItIsDrawn() {
        let (_, parent, child) = fixture(child: ["rotate_axis": [0, 1, 0]], degrees: 60)
        XCTAssertTrue(hit(parent, 75, 45) === child, "inside the drawn quad, outside the flat frame")
        XCTAssertTrue(hit(parent, 100, 100) === child, "the centre")
        XCTAssertFalse(hit(parent, 140, 100) === child, "inside the flat frame, beyond the far edge")
        XCTAssertFalse(hit(parent, 55, 100) === child, "inside the flat frame, before the near edge")
        // A click inside resolves through the same plane, and is inside.
        let inWindow = parent.convert(NSPoint(x: 75, y: 45), to: nil)
        XCTAssertTrue(child.bounds.contains(child.local(inWindow)), "\(child.local(inWindow))")
        XCTAssertTrue(child.pressInside(inWindow))
        XCTAssertFalse(child.pressInside(parent.convert(NSPoint(x: 140, y: 100), to: nil)))
    }

    /// A layer playing a transform animation turns about its centre
    /// (`NodeView.anchorLayer`); the perspective it holds for its children
    /// is about its anchor, so it is placed again as the anchor moves, both
    /// ways, and the turned child stays where it was drawn.
    func testAnAnimatedHolderKeepsItsPerspective() {
        let (p, parent, child) = fixture(child: ["rotate_axis": [0, 1, 0]], degrees: 60)
        func width() -> CGFloat {
            let xs = [CGPoint(x: 0, y: 0), CGPoint(x: 100, y: 0), CGPoint(x: 0, y: 100), CGPoint(x: 100, y: 100)].map { NodeView.map(child.plane!, $0).x }
            return xs.max()! - xs.min()!
        }
        let drawn = width()
        XCTAssertEqual(drawn, 52.46, accuracy: 0.01)
        p.apply(wireBatch([["op": "animations", "id": 1, "specs": [["id": "grow#0#transform.scale.x", "k": "transform.scale.x", "s": 0.0, "dl": 0.0,
            "d": 1.0, "n": -1.0, "t": [0.0, 1.0], "v": [1.0, 2.0], "c": [], "fill": 0.0]]]]))
        XCTAssertEqual(parent.layer?.anchorPoint, CGPoint(x: 0.5, y: 0.5))
        XCTAssertEqual(width(), drawn, accuracy: 0.01)
        XCTAssertTrue(hit(parent, 75, 45) === child)
        p.apply(wireBatch([["op": "animations", "id": 1, "specs": []]]))
        XCTAssertEqual(parent.layer?.anchorPoint, .zero)
        XCTAssertEqual(width(), drawn, accuracy: 0.01)
    }

    // Moved 100 px toward the viewer under a 300 px perspective from the
    // top left, a 60 px box at (100, 100) is drawn half again as large at
    // (150, 150)…(240, 240), clear of its frame.
    func testABoxMovedAlongZIsHitWhereItIsDrawn() {
        let (_, parent, child) = fixture(parent: ["perspective": 300.0, "perspective_origin": [0.0, 0.0]], size: 300,
                                         child: ["translate_z": 100.0], frame: [100, 100, 60, 60])
        XCTAssertTrue(hit(parent, 200, 200) === child)
        XCTAssertTrue(hit(parent, 235, 235) === child)
        XCTAssertFalse(hit(parent, 110, 110) === child, "its flat frame, where nothing of it is drawn")
    }

    func testAHiddenBackFaceTakesNoHit() {
        let (_, parent, child) = fixture(child: ["rotate_axis": [0, 1, 0], "backface_visibility": "hidden"], degrees: 150)
        XCTAssertFalse(hit(parent, 100, 100) === child)
        let (_, shown, back) = fixture(child: ["rotate_axis": [0, 1, 0]], degrees: 150)
        XCTAssertTrue(hit(shown, 100, 100) === back, "a visible back face is hit")
        let (_, front, face) = fixture(child: ["rotate_axis": [0, 1, 0], "backface_visibility": "hidden"], degrees: 30)
        XCTAssertTrue(hit(front, 100, 100) === face, "a hidden back face turned toward the viewer is hit")
    }

    // 2D transforms: AppKit places a box at its frame whatever its layer's
    // transform, so these go through the same plane.
    func testATranslatedBoxIsHitWhereItIsDrawn() {
        let (_, parent, child) = fixture(parent: [:], size: 300, child: [:], frame: [50, 50, 60, 60],
                                         present: [["op": "present", "id": 2, "property": "translate", "x": 100.0, "y": 0.0]])
        XCTAssertTrue(hit(parent, 180, 80) === child, "where it is drawn, 150…210")
        XCTAssertFalse(hit(parent, 80, 80) === child, "its flat frame")
        let inWindow = parent.convert(NSPoint(x: 180, y: 80), to: nil)
        XCTAssertEqual(child.local(inWindow).x, 30, accuracy: 1e-6)
        XCTAssertEqual(child.local(inWindow).y, 30, accuracy: 1e-6)
        XCTAssertTrue(child.pressInside(inWindow))
    }

    func testARotatedBoxIsHitWhereItIsDrawn() {
        // Turned 45° about its centre (150, 150): a diamond whose top corner
        // is at y ≈ 79 and whose sides cut off the frame's corners.
        let (_, parent, child) = fixture(parent: [:], size: 300, child: [:], frame: [100, 100, 100, 100], degrees: 45)
        XCTAssertTrue(hit(parent, 150, 85) === child, "the diamond's top corner, above the frame")
        XCTAssertFalse(hit(parent, 105, 105) === child, "the frame's corner, outside the diamond")
    }

    func testAPressIsUndoneOnce() {
        // Pressed to half its size about its centre (100, 100): drawn at
        // 75…125. The hit is where it is drawn; whether a held press is still
        // inside is the box unpressed, its plane's press undone once.
        let (_, parent, child) = fixture(parent: [:], child: ["press_scale": 0.5])
        child.press = PressFeedback(from: 0.5, to: 0.5, start: 0)
        child.applyTransform()
        XCTAssertEqual(child.pressFactor, 0.5, accuracy: 1e-9)
        XCTAssertTrue(hit(parent, 100, 100) === child)
        XCTAssertFalse(hit(parent, 60, 100) === child, "outside the pressed box as drawn")
        XCTAssertTrue(child.pressInside(parent.convert(NSPoint(x: 60, y: 100), to: nil)), "inside the box unpressed")
        XCTAssertFalse(child.pressInside(parent.convert(NSPoint(x: 40, y: 100), to: nil)), "outside it")
    }

    // A canvas whose surface placed a 60 pt button 50 pt in, inside a box
    // translated 100 pt: the button is drawn at (150, 50)…(210, 110) of the
    // box's untranslated space. The hit, a point in the button (the release's
    // inside test, inline and SVG targets) and the agent's box all compose
    // the ancestor's transform, the placement and the button's own space.
    func testACanvasPlacedChildInsideATranslatedBoxResolvesWhereDrawn() throws {
        _ = NSApplication.shared
        let session = ExactApp.shared.makeSession(label: "placed-in-translated")
        defer { session.destroy() }
        let p = session.presenter
        p.viewport.frame = NSRect(x: 0, y: 0, width: 400, height: 400)
        let window = NSWindow(contentRect: p.viewport.frame, styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = p.viewport
        self.window = window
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
        p.viewport.layoutSubtreeIfNeeded()
        let box = try XCTUnwrap(p.views[1]), button = try XCTUnwrap(p.views[3])
        button.placement = [1, 0, 50, 0, 1, 50, 0, 0, 1, 0]
        button.alphaValue = 0
        // Points in the box's untranslated space, which AppKit's own
        // conversion uses (it ignores the layer's transform).
        let sup = try XCTUnwrap(box.superview)
        func inWindow(_ x: CGFloat, _ y: CGFloat) -> NSPoint { box.convert(NSPoint(x: x, y: y), to: nil) }
        XCTAssertTrue(box.hitTest(sup.convert(NSPoint(x: 180, y: 80), from: box)) === button, "where it is drawn")
        XCTAssertFalse(box.hitTest(sup.convert(NSPoint(x: 80, y: 80), from: box)) === button, "placed, but not translated")
        // A point that misses every placed child is the canvas's, unless the
        // canvas lets the pointer through (Grok's batch 2 review).
        let canvas = try XCTUnwrap(p.views[2])
        XCTAssertTrue(box.hitTest(sup.convert(NSPoint(x: 180, y: 150), from: box)) === canvas)
        canvas.applyStyle(["pointer_events": "none"])
        XCTAssertFalse(box.hitTest(sup.convert(NSPoint(x: 180, y: 150), from: box)) === canvas, "pointer-events: none")
        XCTAssertTrue(box.hitTest(sup.convert(NSPoint(x: 180, y: 80), from: box)) === button, "its placed child still takes it")
        canvas.applyStyle([:])
        XCTAssertEqual(button.local(inWindow(180, 80)).x, 30, accuracy: 1e-6)
        XCTAssertEqual(button.local(inWindow(180, 80)).y, 30, accuracy: 1e-6)
        XCTAssertTrue(button.pressInside(inWindow(180, 80)), "a release where it is drawn is inside")
        XCTAssertFalse(button.pressInside(inWindow(80, 80)))
        let seen = Agent(session: session).box(button)
        let clip = p.viewport.contentView
        let expected = clip.convert(NSPoint(x: 150, y: 50), from: box)
        XCTAssertEqual(seen.minX, expected.x - clip.bounds.origin.x, accuracy: 1e-6)
        XCTAssertEqual(seen.minY, expected.y - clip.bounds.origin.y, accuracy: 1e-6)
        XCTAssertEqual(seen.width, 60, accuracy: 1e-6)
        XCTAssertEqual(seen.height, 60, accuracy: 1e-6)

        button.placementHidden = true
        button.placement = nil
        button.alphaValue = 1
        XCTAssertFalse(hit(box, 180, 80) === button, "A hidden placement has no hit")
        XCTAssertEqual(button.accessibilityFrame(), .zero)

        let child = NodeView(id: 4, kind: "view", presenter: p)
        button.addSubview(child)
        button.removeFromSuperview()
        XCTAssertTrue(child.placedAncestor === button, "A detached hidden placement still covers its children")
        let replacement = NodeView(id: button.id, kind: "view", presenter: p)
        replacement.addSubview(child)
        replacement.placement = [1, 0, 0, 0, 1, 0, 0, 0, 1, 0]
        button.placementHidden = false
        XCTAssertTrue(child.placedAncestor === replacement, "Clearing the old view leaves its replacement placed")
        replacement.placement = nil
        XCTAssertNil(child.placedAncestor)
        try XCTUnwrap(canvas.overlay).addSubview(button)
        XCTAssertTrue(hit(box, 120, 20) === button, "Clearing placement restores the ordinary hit")
    }

    func testAnUnturnedBoxIsUnchanged() {
        let (_, parent, child) = fixture(child: ["rotate_axis": [0, 1, 0]], degrees: 0)
        XCTAssertTrue(hit(parent, 55, 55) === child)
        XCTAssertTrue(hit(parent, 145, 145) === child)
        XCTAssertFalse(hit(parent, 45, 100) === child)
        let inWindow = parent.convert(NSPoint(x: 60, y: 70), to: nil)
        XCTAssertEqual(child.local(inWindow).x, 10, accuracy: 1e-6)
        XCTAssertEqual(child.local(inWindow).y, 20, accuracy: 1e-6)
        let (_, flat, plain) = fixture(child: [:])
        XCTAssertNil(plain.plane, "an untransformed box keeps AppKit's own geometry")
        XCTAssertTrue(hit(flat, 55, 55) === plain)
    }

    /// The document reaches each box where it is drawn: a plain box outside
    /// the root's laid-out content, and a box under a translated one, moved
    /// with it (`documentOverflow`).
    func testTheDocumentReachesBoxesWhereTheyAreDrawn() {
        _ = NSApplication.shared
        let p = Presenter()
        p.viewport.frame = NSRect(x: 0, y: 0, width: 400, height: 300)
        let window = NSWindow(contentRect: p.viewport.frame, styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = p.viewport
        self.window = window
        p.apply(wireBatch((1...5).map { ["op": "create", "id": $0, "kind": "view", "style": [String: Any]()] } + [
            ["op": "children", "id": 1, "ids": [2, 4]],
            ["op": "children", "id": 2, "ids": [3]],
            ["op": "children", "id": 4, "ids": [5]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 300.0],
            ["op": "content", "id": 1, "w": 400.0, "h": 300.0],
            ["op": "frame", "id": 2, "x": 10.0, "y": 10.0, "w": 100.0, "h": 50.0],
            ["op": "frame", "id": 3, "x": 590.0, "y": 20.0, "w": 10.0, "h": 10.0],
            ["op": "frame", "id": 4, "x": 0.0, "y": 100.0, "w": 100.0, "h": 50.0],
            ["op": "frame", "id": 5, "x": 0.0, "y": 0.0, "w": 40.0, "h": 400.0],
            ["op": "present", "id": 4, "property": "translate", "x": 0.0, "y": 200.0, "w": 0.0, "h": 0.0],
        ]))
        p.viewport.layoutSubtreeIfNeeded()
        p.fitDocument()
        XCTAssertEqual(p.root.frame.width, 610, accuracy: 1e-6, "the plain box's right edge: 10 + 590 + 10")
        XCTAssertEqual(p.root.frame.height, 700, accuracy: 1e-6, "the moved box's child: 100 + 200 + 400")
    }

    /// A one-axis overflow clip (`clip` beside `visible`) bounds descendants
    /// on its clipped axis while still letting them extend `documentOverflow`
    /// past its visible axis.
    func testOneAxisClipExtendsDocumentOverflowOnItsVisibleAxisOnly() {
        _ = NSApplication.shared
        let p = Presenter()
        p.viewport.frame = NSRect(x: 0, y: 0, width: 400, height: 300)
        let window = NSWindow(contentRect: p.viewport.frame, styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = p.viewport
        self.window = window
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "style": [String: Any]()],
            ["op": "create", "id": 2, "kind": "view", "style": ["overflow_x": "clip", "overflow_y": "visible"]],
            ["op": "create", "id": 3, "kind": "view", "style": [String: Any]()],
            ["op": "create", "id": 4, "kind": "view", "style": [String: Any]()],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "children", "id": 2, "ids": [3, 4]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 300.0],
            ["op": "content", "id": 1, "w": 400.0, "h": 300.0],
            ["op": "frame", "id": 2, "x": 10.0, "y": 10.0, "w": 100.0, "h": 50.0],
            // Past the visible Y axis (bottom = 10 + 500 = 510), within clipped X.
            ["op": "frame", "id": 3, "x": 10.0, "y": 400.0, "w": 40.0, "h": 100.0],
            // Past the clipped X axis (right = 10 + 700 = 710): clipped to 110, must not widen root.
            ["op": "frame", "id": 4, "x": 600.0, "y": 0.0, "w": 100.0, "h": 40.0],
        ]))
        p.viewport.layoutSubtreeIfNeeded()
        p.fitDocument()
        XCTAssertEqual(p.root.frame.width, 400, accuracy: 1e-6, "clipped X descendant must not widen document")
        XCTAssertEqual(p.root.frame.height, 510, accuracy: 1e-6, "visible Y descendant extends document: 10 + 400 + 100")

        let moveChild = wireBatch([["op": "present", "id": 3, "property": "translate", "x": 0, "y": 100]])
        p.apply(moveChild)
        XCTAssertEqual(p.root.frame.height, 610, accuracy: 1e-6)
        p.apply(wireBatch([["op": "style", "id": 2, "style": ["overflow_x": "clip", "overflow_y": "clip"]]]))
        XCTAssertEqual(p.root.frame.height, 300, accuracy: 1e-6)
        XCTAssertTrue(p.preservesDocumentFit(moveChild))
        p.apply(moveChild)
        XCTAssertEqual(p.root.frame.height, 300, accuracy: 1e-6)

        p.apply(wireBatch([["op": "present", "id": 2, "property": "translate", "x": 0, "y": 400]]))
        XCTAssertEqual(p.root.frame.height, 460, accuracy: 1e-6, "the clipping box itself moved")
    }

    /// A 2D reflection (`matrix(-1, 0, 0, 1, 0, 0)` or `scale="-1 1"`) with
    /// `backface-visibility="hidden"` keeps its front face and hit area, while
    /// a 3D back face (`rotateY(180deg)` with or without 2D reflection, or a
    /// perspective-induced back face) remains hidden.
    func testReflectedBoxWithHiddenBackfaceKeepsItsHitArea() throws {
        // 1. 2D reflection via `transform: matrix(-1, 0, 0, 1, 0, 0)`.
        let (p, parent, child) = fixture(parent: [:], size: 200, child: [
            "background_color": [255.0, 0.0, 0.0, 255.0],
            "backface_visibility": "hidden",
            "transform": [-1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
        ], frame: [50, 50, 100, 100])
        XCTAssertFalse(child.hidesBack(), "2D reflection keeps front face")
        XCTAssertTrue(hit(parent, 100, 100) === child, "reflected button keeps center hit")
        XCTAssertTrue(child.pressInside(parent.convert(NSPoint(x: 100, y: 100), to: nil)))
        let shot = try XCTUnwrap(Capture.picture(of: parent, scale: 1))
        let px = try XCTUnwrap(shot.colorAt(x: 100, y: 100))
        XCTAssertGreaterThan(px.redComponent, 0.9, "2D reflected button still draws under isDoubleSided=false")

        // 2. 2D reflection via `scale: -1 1`.
        p.apply(wireBatch([
            ["op": "style", "id": 2, "style": ["backface_visibility": "hidden"]],
            ["op": "present", "id": 2, "property": "scale", "x": -1.0, "y": 1.0],
        ]))
        XCTAssertFalse(child.hidesBack(), "scale(-1, 1) keeps front face")
        XCTAssertTrue(hit(parent, 100, 100) === child, "scale(-1, 1) button keeps center hit")

        // 3. 3D `rotateY(180deg)` combined with 2D `matrix(-1, 0, 0, 1, 0, 0)` is STILL back-facing.
        p.apply(wireBatch([
            ["op": "present", "id": 2, "property": "scale", "x": 1.0, "y": 1.0],
            ["op": "style", "id": 2, "style": [
                "rotate_axis": [0.0, 1.0, 0.0],
                "backface_visibility": "hidden",
                "transform": [-1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
            ]],
            ["op": "present", "id": 2, "property": "rotate", "x": 180.0],
        ]))
        XCTAssertTrue(child.hidesBack(), "rotateY(180deg) + 2D reflection is still back-facing")
        XCTAssertFalse(hit(parent, 100, 100) === child, "back-facing rotated+reflected button takes no hit")

        // 4. Perspective-induced back face: `rotateY(80deg)` shifted +150 under `perspective: 200` hides, -150 hits.
        let (p2, perspParent, perspChild) = fixture(parent: ["perspective": 200.0, "perspective_origin": [200.0, 200.0]], size: 400, child: [
            "rotate_axis": [0.0, 1.0, 0.0],
            "backface_visibility": "hidden",
        ], frame: [150, 150, 100, 100], degrees: 80, present: [
            ["op": "present", "id": 2, "property": "translate", "x": 150.0, "y": 0.0],
        ])
        XCTAssertTrue(perspChild.hidesBack(), "perspective back face hides")
        XCTAssertFalse(hit(perspParent, 357, 200) === perspChild)
        p2.apply(wireBatch([["op": "present", "id": 2, "property": "translate", "x": -150.0, "y": 0.0]]))
        XCTAssertFalse(perspChild.hidesBack(), "perspective front face hits")
        XCTAssertTrue(hit(perspParent, 38, 200) === perspChild)
    }

    /// Cancelling invertible scales (`2,000,000` on parent × `0.0000005` on child,
    /// whose local determinant is `2.5e-13`) stay invertible and take hits, while
    /// truly singular and edge-on matrices remain rejected.
    func testCancellingExtremeScalesKeepTheirHitArea() {
        let (p, parent, child) = fixture(parent: [
            "transform_origin": [0.0, 0.0],
            "transform": [2_000_000.0, 0.0, 0.0, 2_000_000.0, 0.0, 0.0],
        ], size: 200, child: [
            "transform_origin": [0.0, 0.0],
            "transform": [0.0000005, 0.0, 0.0, 0.0000005, 0.0, 0.0],
        ], frame: [0, 0, 100, 100])
        XCTAssertNotNil(child.plane.flatMap(NodeView.invert), "scale(5e-7) homography stays invertible")
        let hitView = p.root.hitTest(NSPoint(x: 50, y: 50))
        XCTAssertTrue(hitView === child, "cancelling 2e6 * 5e-7 scales keep center hit; got \(String(describing: hitView))")
        XCTAssertTrue(child.pressInside(p.root.convert(NSPoint(x: 50, y: 50), to: nil)))

        // Truly singular and edge-on matrices still fail `invert`.
        XCTAssertNil(NodeView.invert([1, 2, 0, 2, 4, 0, 0, 0, 1]))
        XCTAssertNil(NodeView.invert([0, 0, 0, 0, 0, 0, 0, 0, 0]))
        XCTAssertNil(NodeView.invert([6.123233995736766e-17, 0, 50, 0, 1, 0, 0, 0, 1]))
        XCTAssertNotNil(NodeView.invert([1, 0, 1e15, 0, 1, 1e15, 0, 0, 1]))
        _ = parent
    }

    /// Subpixel `perspective` (`< 1px`) uses `1px` (CSS Transforms 2 §4.1),
    /// and an outer `svg` viewport keeps its `transform` for drawing and hits.
    func testSubpixelPerspectiveClampsToOnePixelAndOuterSvgAppliesTransform() throws {
        let (_, perspParent, perspChild) = fixture(
            parent: ["perspective": 0.5, "perspective_origin": [100.0, 100.0]],
            size: 200,
            child: ["translate_z": -1.0],
            frame: [50, 50, 100, 100]
        )
        // With `d` clamped to 1px, `z = -1` gives `w = 2` -> 50x50 centered at (100, 100) -> x = 75..125.
        // Unclamped `d = 0.5` would give `w = 3` -> x = 83.33..116.67, missing (78, 100).
        XCTAssertTrue(hit(perspParent, 78, 100) === perspChild, "clamped 1px perspective hits (78, 100)")
        XCTAssertFalse(hit(perspParent, 70, 100) === perspChild, "outside clamped 75..125 misses (70, 100)")

        // Outer `svg` viewport applies `translate(120, 0)` to its layer and hit area.
        let p = Presenter()
        p.root.frame = NSRect(x: 0, y: 0, width: 240, height: 100)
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
        XCTAssertEqual(svg.layer?.transform.m41 ?? 0, 120, accuracy: 0.01)
        XCTAssertTrue(hit(parent, 145, 25) === svg, "translated outer svg takes hit at (145, 25)")
        XCTAssertFalse(hit(parent, 25, 25) === svg, "translated outer svg misses old rect (25, 25)")
    }

    /// A press or drag inside a `textarea` or `input` under a `translateX(…)` or
    /// `rotate(…)` box places the caret and selection at the drawn character, not
    /// where the box would lie untransformed (#3322).
    func testTransformedTextAreaAndFieldPlaceCaretAtClickedCharacter() throws {
        _ = NSApplication.shared
        let sample = "0123456789abcdefghij"

        func glyphMidpoint(in editor: NSTextView, at index: Int) -> NSPoint {
            let range = NSRange(location: index, length: 1)
            if let lm = editor.layoutManager, let tc = editor.textContainer {
                lm.ensureLayout(for: tc)
                let rect = lm.boundingRect(forGlyphRange: lm.glyphRange(forCharacterRange: range, actualCharacterRange: nil), in: tc)
                return NSPoint(x: editor.textContainerOrigin.x + rect.minX + 1, y: editor.textContainerOrigin.y + rect.midY)
            }
            let screen = editor.firstRect(forCharacterRange: range, actualRange: nil)
            let local = editor.convert(editor.window!.convertFromScreen(screen), from: nil)
            return NSPoint(x: local.minX + 1, y: local.midY)
        }

        func clickAndRelease(in window: NSWindow, at windowPoint: NSPoint, dragTo: NSPoint? = nil) -> NSView? {
            let hitView = window.contentView?.hitTest(windowPoint)
            let t0 = ProcessInfo.processInfo.systemUptime
            let endPt = dragTo ?? windowPoint
            let up = NSEvent.mouseEvent(with: .leftMouseUp, location: endPt, modifierFlags: [], timestamp: t0 + 0.02, windowNumber: window.windowNumber, context: nil, eventNumber: 1, clickCount: 1, pressure: 0)!
            NSApp.postEvent(up, atStart: true)
            if let dragTo {
                let drag = NSEvent.mouseEvent(with: .leftMouseDragged, location: dragTo, modifierFlags: [], timestamp: t0 + 0.01, windowNumber: window.windowNumber, context: nil, eventNumber: 1, clickCount: 1, pressure: 1)!
                NSApp.postEvent(drag, atStart: true)
            }
            let down = NSEvent.mouseEvent(with: .leftMouseDown, location: windowPoint, modifierFlags: [], timestamp: t0, windowNumber: window.windowNumber, context: nil, eventNumber: 1, clickCount: 1, pressure: 1)!
            hitView?.mouseDown(with: down)
            return hitView
        }

        let cases: [(name: String, present: [[String: Any]])] = [
            ("translateX", [["op": "present", "id": 1, "property": "translate", "x": 140.0, "y": 0.0]]),
            ("rotate", [["op": "present", "id": 1, "property": "rotate", "x": 35.0]]),
        ]

        for tc in cases {
            // 1. Textarea under a transformed ancestor box: click + drag selection.
            let p1 = Presenter()
            p1.viewport.frame = NSRect(x: 0, y: 0, width: 500, height: 300)
            let w1 = NSWindow(contentRect: p1.viewport.frame, styleMask: [.titled], backing: .buffered, defer: false)
            w1.isReleasedWhenClosed = false
            w1.contentView = p1.viewport
            defer { p1.reset(); w1.close() }
            p1.apply(wireBatch([
                ["op": "create", "id": 1, "kind": "view", "style": [:]],
                ["op": "create", "id": 2, "kind": "textarea", "handlers": ["input"], "props": ["value": sample],
                 "style": ["font_family": "Menlo", "font_size": 14.0]],
                ["op": "children", "id": 1, "ids": [2]],
                ["op": "roots", "ids": [1]],
                ["op": "frame", "id": 1, "x": 40.0, "y": 60.0, "w": 240.0, "h": 80.0],
                ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 240.0, "h": 80.0],
            ] + tc.present))
            p1.viewport.layoutSubtreeIfNeeded()
            let areaNode = try XCTUnwrap(p1.views[2])
            let tv = try XCTUnwrap(areaNode.textArea)
            let pChar3 = areaNode.drawnPoint(areaNode.convert(glyphMidpoint(in: tv, at: 3), from: tv))
            let pChar10 = areaNode.drawnPoint(areaNode.convert(glyphMidpoint(in: tv, at: 10), from: tv))

            let hitArea = clickAndRelease(in: w1, at: pChar3)
            XCTAssertTrue(hitArea === tv, "\(tc.name) textarea hit")
            XCTAssertEqual(tv.selectedRange(), NSRange(location: 3, length: 0), "\(tc.name) textarea click places caret at 3")

            _ = clickAndRelease(in: w1, at: pChar3, dragTo: pChar10)
            XCTAssertEqual(tv.selectedRange(), NSRange(location: 3, length: 7), "\(tc.name) textarea drag selects 3..<10")
            XCTAssertEqual(Presenter.caret(in: tv, at: pChar3), 3, "\(tc.name) Presenter.caret maps through plane")

            // 2. Plain input field under a transformed ancestor box: unfocused click, focused click, and drag selection.
            let p2 = Presenter()
            p2.viewport.frame = NSRect(x: 0, y: 0, width: 500, height: 300)
            let w2 = NSWindow(contentRect: p2.viewport.frame, styleMask: [.titled], backing: .buffered, defer: false)
            w2.isReleasedWhenClosed = false
            w2.contentView = p2.viewport
            defer { p2.reset(); w2.close() }
            p2.apply(wireBatch([
                ["op": "create", "id": 1, "kind": "view", "style": [:]],
                ["op": "create", "id": 2, "kind": "input", "handlers": ["input"], "props": ["type": "text", "value": sample],
                 "style": ["appearance": "none", "font_family": "Menlo", "font_size": 14.0]],
                ["op": "children", "id": 1, "ids": [2]],
                ["op": "roots", "ids": [1]],
                ["op": "frame", "id": 1, "x": 40.0, "y": 60.0, "w": 240.0, "h": 34.0],
                ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 240.0, "h": 34.0],
            ] + tc.present))
            p2.viewport.layoutSubtreeIfNeeded()
            let fieldNode = try XCTUnwrap(p2.views[2])
            let field = try XCTUnwrap(fieldNode.field)
            // Measure exact glyph positions using the field's editor once, then blur so the first test exercises unfocused click-to-focus.
            XCTAssertTrue(w2.makeFirstResponder(field))
            let measuredEditor = try XCTUnwrap(field.currentEditor() as? NSTextView)
            let fChar3 = fieldNode.drawnPoint(fieldNode.convert(glyphMidpoint(in: measuredEditor, at: 3), from: measuredEditor))
            let fChar10 = fieldNode.drawnPoint(fieldNode.convert(glyphMidpoint(in: measuredEditor, at: 10), from: measuredEditor))
            w2.makeFirstResponder(nil)
            XCTAssertNil(field.currentEditor())

            let hitField = clickAndRelease(in: w2, at: fChar3)
            XCTAssertTrue(hitField === field, "\(tc.name) unfocused field hit")
            let editor = try XCTUnwrap(field.currentEditor() as? NSTextView)
            XCTAssertEqual(editor.selectedRange(), NSRange(location: 3, length: 0), "\(tc.name) unfocused input click places caret at 3")

            let hitFocused = clickAndRelease(in: w2, at: fChar10)
            XCTAssertTrue(hitFocused === editor, "\(tc.name) focused field editor hit")
            XCTAssertEqual(editor.selectedRange(), NSRange(location: 10, length: 0), "\(tc.name) focused input click places caret at 10")

            _ = clickAndRelease(in: w2, at: fChar3, dragTo: fChar10)
            XCTAssertEqual(editor.selectedRange(), NSRange(location: 3, length: 7), "\(tc.name) focused input drag selects 3..<10")
            XCTAssertEqual(Presenter.caret(in: editor, at: fChar3), 3, "\(tc.name) Presenter.caret maps field editor through plane")

            // 3. Password (SecureField) under a transformed ancestor box: unfocused click + focused click.
            let p3 = Presenter()
            p3.viewport.frame = NSRect(x: 0, y: 0, width: 500, height: 300)
            let w3 = NSWindow(contentRect: p3.viewport.frame, styleMask: [.titled], backing: .buffered, defer: false)
            w3.isReleasedWhenClosed = false
            w3.contentView = p3.viewport
            defer { p3.reset(); w3.close() }
            p3.apply(wireBatch([
                ["op": "create", "id": 1, "kind": "view", "style": [:]],
                ["op": "create", "id": 2, "kind": "input", "handlers": ["input"], "props": ["type": "password", "value": sample],
                 "style": ["appearance": "none", "font_family": "Menlo", "font_size": 14.0]],
                ["op": "children", "id": 1, "ids": [2]],
                ["op": "roots", "ids": [1]],
                ["op": "frame", "id": 1, "x": 40.0, "y": 60.0, "w": 240.0, "h": 34.0],
                ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 240.0, "h": 34.0],
            ] + tc.present))
            p3.viewport.layoutSubtreeIfNeeded()
            let secNode = try XCTUnwrap(p3.views[2])
            let secField = try XCTUnwrap(secNode.field as? NSSecureTextField)
            XCTAssertTrue(w3.makeFirstResponder(secField))
            let secMeasured = try XCTUnwrap(secField.currentEditor() as? NSTextView)
            let sChar3 = secNode.drawnPoint(secNode.convert(glyphMidpoint(in: secMeasured, at: 3), from: secMeasured))
            let sChar10 = secNode.drawnPoint(secNode.convert(glyphMidpoint(in: secMeasured, at: 10), from: secMeasured))
            w3.makeFirstResponder(nil)
            XCTAssertNil(secField.currentEditor())

            _ = clickAndRelease(in: w3, at: sChar3)
            let secEditor = try XCTUnwrap(secField.currentEditor() as? NSTextView)
            XCTAssertEqual(secEditor.selectedRange(), NSRange(location: 3, length: 0), "\(tc.name) unfocused password click places caret at 3")

            _ = clickAndRelease(in: w3, at: sChar10)
            XCTAssertEqual(secEditor.selectedRange(), NSRange(location: 10, length: 0), "\(tc.name) focused password click places caret at 10")

            _ = clickAndRelease(in: w3, at: sChar3, dragTo: sChar10)
            XCTAssertEqual(secEditor.selectedRange(), NSRange(location: 3, length: 7), "\(tc.name) focused password drag selects 3..<10")
        }
    }
}
#endif
