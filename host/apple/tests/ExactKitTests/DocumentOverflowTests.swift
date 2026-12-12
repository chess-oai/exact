import XCTest
#if canImport(UIKit)
import UIKit
#else
import AppKit
#endif
@testable import ExactKit

final class DocumentOverflowTests: XCTestCase {
    func testACollapsedSubtreeAddsNoTransformedDocumentOverflow() throws {
        #if os(macOS)
        _ = NSApplication.shared
        #endif
        let p = Presenter()
        p.viewport.frame = CGRect(x: 0, y: 0, width: 120, height: 120)
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "view"],
            ["op": "create", "id": 3, "kind": "view"],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "children", "id": 2, "ids": [3]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 120, "h": 120],
            ["op": "frame", "id": 2, "x": 0, "y": 0, "w": 100, "h": 100],
            ["op": "frame", "id": 3, "x": 0, "y": 0, "w": 160, "h": 400],
            ["op": "content", "id": 1, "w": 120, "h": 120],
            ["op": "present", "id": 2, "property": "scale", "x": 1, "y": 0]
        ]))
        let reach = try XCTUnwrap(p.views[1]).documentOverflow(in: p.root)
        XCTAssertEqual(reach.maxX, 120, accuracy: 0.01)
        XCTAssertEqual(reach.maxY, 120, accuracy: 0.01)
    }

    func testPerAxisScaleExtendsOnlyItsOwnAxisAndKeepsLayoutOverflow() throws {
        #if os(macOS)
        _ = NSApplication.shared
        #endif
        let p = Presenter()
        p.viewport.frame = CGRect(x: 0, y: 0, width: 200, height: 200)
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "view"],
            ["op": "children", "id": 1, "ids": [2]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 200, "h": 200],
            ["op": "frame", "id": 2, "x": 150, "y": 150, "w": 100, "h": 100],
            ["op": "content", "id": 1, "w": 250, "h": 250],
            ["op": "present", "id": 2, "property": "scale", "x": 3, "y": 0.5]
        ]))
        let root = try XCTUnwrap(p.views[1])
        let reach = root.documentOverflow(in: p.root)
        XCTAssertEqual(reach.maxX, 350, accuracy: 0.01)
        XCTAssertEqual(reach.maxY, 250, accuracy: 0.01)
        p.apply(wireBatch([["op": "present", "id": 2, "property": "scale", "x": -3, "y": 0]]))
        let collapsed = root.documentOverflow(in: p.root)
        XCTAssertTrue(OverflowPaint.finite(collapsed))
        XCTAssertGreaterThanOrEqual(collapsed.maxY, 250)
    }

    func testAFractionalRootEndingAtTheViewportDoesNotAddAScroller() throws {
        #if os(macOS)
        _ = NSApplication.shared
        #endif
        let p = Presenter()
        p.viewport.frame = CGRect(x: 0, y: 0, width: 500, height: 300)
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 103.6875, "y": 0, "w": 396.3125, "h": 80],
            ["op": "content", "id": 1, "w": 396.3125, "h": 80],
        ]))
        let root = try XCTUnwrap(p.views[1])
        XCTAssertEqual(root.documentOverflow(in: p.root).maxX, 500, accuracy: 0.01)
        p.apply(wireBatch([["op": "content", "id": 1, "w": 398.3125, "h": 80]]))
        XCTAssertEqual(root.documentOverflow(in: p.root).maxX, 502, accuracy: 0.01)
    }

    func testTransformedDescendantsExtendTheDocumentUntilAClippingBox() throws {
        #if os(macOS)
        _ = NSApplication.shared
        #endif
        let p = Presenter()
        p.viewport.frame = CGRect(x: 0, y: 0, width: 200, height: 200)
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "view"],
            ["op": "children", "id": 1, "ids": [2]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 200, "h": 200],
            ["op": "frame", "id": 2, "x": 0, "y": 150, "w": 100, "h": 100],
            ["op": "content", "id": 1, "w": 200, "h": 250],
            ["op": "present", "id": 2, "property": "translate", "x": 0, "y": 250]
        ]))
        XCTAssertEqual(p.root.frame.height, 500, accuracy: 0.01)
        p.apply(wireBatch([["op": "style", "id": 1, "style": ["overflow_x": "hidden", "overflow_y": "hidden"]]]))
        XCTAssertEqual(p.root.frame.height, 200, accuracy: 0.01)
    }

    func testRootRotationBringsNegativeOverflowIntoTheDocument() throws {
        #if os(macOS)
        _ = NSApplication.shared
        #endif
        let p = Presenter()
        p.viewport.frame = CGRect(x: 0, y: 0, width: 200, height: 200)
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "view"],
            ["op": "children", "id": 1, "ids": [2]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 200, "h": 200],
            ["op": "frame", "id": 2, "x": 0, "y": -100, "w": 100, "h": 100],
            ["op": "content", "id": 1, "w": 200, "h": 200],
            ["op": "present", "id": 1, "property": "rotate", "x": 180]
        ]))
        XCTAssertEqual(p.root.frame.height, 300, accuracy: 0.01)
    }

    func testSingularTransformListAddsNoDocumentOverflow() throws {
        #if os(macOS)
        _ = NSApplication.shared
        #endif
        let p = Presenter()
        p.viewport.frame = CGRect(x: 0, y: 0, width: 300, height: 400)
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "view", "style": ["transform": [0, 0, 0, 0, 0, 0]]],
            ["op": "children", "id": 1, "ids": [2]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 300, "h": 400],
            ["op": "frame", "id": 2, "x": 0, "y": 0, "w": 100, "h": 100],
            ["op": "content", "id": 1, "w": 300, "h": 400],
            ["op": "present", "id": 2, "property": "translate", "x": 500, "y": 0],
        ]))
        let root = try XCTUnwrap(p.views[1])
        XCTAssertEqual(root.documentOverflow(in: p.root).maxX, 300, accuracy: 0.01)
        p.apply(wireBatch([
            ["op": "present", "id": 2, "property": "translate", "x": 0, "y": 0],
            ["op": "style", "id": 2, "style": ["transform_origin": [500.0, 0.0], "transform": [0, 0, 0, 0, 0, 0]]],
        ]))
        XCTAssertEqual(root.documentOverflow(in: p.root).maxX, 300, accuracy: 0.01)
        p.apply(wireBatch([
            ["op": "style", "id": 1, "style": ["transform": [0, 0, 0, 0, 0, 0]]],
            ["op": "present", "id": 1, "property": "translate", "x": 500, "y": 0],
        ]))
        XCTAssertTrue(root.documentOverflow(in: p.root).isNull, "a singular root draws nothing")
        p.fitDocument()
        XCTAssertEqual(p.root.frame.width, 300, accuracy: 0.01, "the document is the viewport")
    }

    /// A root's own transform maps all it holds as one rectangle, the edges
    /// before its origin included: `[0, -300, 310, 100]` under
    /// `skewX(-45deg)` reaches x = 610, as Chromium's document does.
    func testARootsTransformMapsWhatItHoldsBeforeItsOrigin() throws {
        #if os(macOS)
        _ = NSApplication.shared
        #endif
        let p = Presenter()
        p.viewport.frame = CGRect(x: 0, y: 0, width: 300, height: 300)
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "style": ["transform_origin": [0.0, 0.0], "transform": [1.0, 0.0, -1.0, 1.0, 0.0, 0.0]]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 100, "h": 100],
            ["op": "content", "id": 1, "x": 0, "y": -300, "w": 310, "h": 400],
        ]))
        XCTAssertEqual(p.root.frame.width, 610, accuracy: 0.01)
    }

    /// A root its transform shrinks counts where it is drawn, not its laid-out
    /// box: 600 px at `scaleX(0.5)` fits a 300 px viewport, as Chromium's
    /// document and the kernel's `scroll(root x)` have it.
    func testARootItsTransformShrinksCountsWhereItIsDrawn() throws {
        #if os(macOS)
        _ = NSApplication.shared
        #endif
        let p = Presenter()
        p.viewport.frame = CGRect(x: 0, y: 0, width: 300, height: 300)
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "style": ["transform_origin": [0.0, 0.0], "transform": [0.5, 0.0, 0.0, 1.0, 0.0, 0.0]]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 600, "h": 100],
            ["op": "content", "id": 1, "w": 600, "h": 100],
        ]))
        XCTAssertEqual(p.root.frame.width, 300, accuracy: 0.01)
        p.apply(wireBatch([["op": "style", "id": 1, "style": [:]]]))
        p.fitDocument()
        XCTAssertEqual(p.root.frame.width, 600, accuracy: 0.01, "untransformed, it scrolls")
    }

    func testOneAxisClipOnShearedWrapperClipsBeforeProjecting() throws {
        #if os(macOS)
        _ = NSApplication.shared
        #endif
        let p = Presenter()
        p.viewport.frame = CGRect(x: 0, y: 0, width: 200, height: 200)
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "view", "style": [
                "overflow_x": "visible",
                "overflow_y": "clip",
                "transform_origin": [0.0, 0.0],
                "transform": [1.0, 0.0, 1.0, 1.0, 0.0, 0.0],
            ]],
            ["op": "create", "id": 3, "kind": "view"],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "children", "id": 2, "ids": [3]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 200, "h": 200],
            ["op": "content", "id": 1, "w": 200, "h": 200],
            ["op": "frame", "id": 2, "x": 0, "y": 0, "w": 100, "h": 60],
            ["op": "frame", "id": 3, "x": 0, "y": 0, "w": 100, "h": 400],
        ]))
        let root = try XCTUnwrap(p.views[1])
        // Clipped to y in [0, 60] before skewX(45deg), the child reaches x = 160 <= 200 (not 500).
        let clipped = root.documentOverflow(in: p.root)
        XCTAssertEqual(clipped.maxX, 200, accuracy: 0.01)
        XCTAssertEqual(clipped.maxY, 200, accuracy: 0.01)
        // A wider 300×400 child clips to y = 60 before shearing, reaching 300 + 60 = 360 (not 700).
        p.apply(wireBatch([["op": "frame", "id": 3, "x": 0, "y": 0, "w": 300, "h": 400]]))
        let wider = root.documentOverflow(in: p.root)
        XCTAssertEqual(wider.maxX, 360, accuracy: 0.01)
        XCTAssertEqual(wider.maxY, 200, accuracy: 0.01)
        // Removing overflow-y: clip projects the full 100×400 sheared reach (x = 500, y = 400).
        p.apply(wireBatch([
            ["op": "frame", "id": 3, "x": 0, "y": 0, "w": 100, "h": 400],
            ["op": "style", "id": 2, "style": [
                "overflow_x": "visible",
                "overflow_y": "visible",
                "transform_origin": [0.0, 0.0],
                "transform": [1.0, 0.0, 1.0, 1.0, 0.0, 0.0],
            ]],
        ]))
        let unclipped = root.documentOverflow(in: p.root)
        XCTAssertEqual(unclipped.maxX, 500, accuracy: 0.01)
        XCTAssertEqual(unclipped.maxY, 400, accuracy: 0.01)
    }

    /// Clipping and scrolling roots count where their transform draws them,
    /// matching Chromium and `Kernel::scroll_max`: shifted/sheared roots remain
    /// reachable, shrunken roots fit the viewport, and singular roots add nothing.
    func testClippingAndScrollingRootsCountWhereDrawn() throws {
        #if os(macOS)
        _ = NSApplication.shared
        #endif
        let skew: [Double] = [1.0, 0.0, 1.0, 1.0, 500.0, 0.0]
        let shrink: [Double] = [0.5, 0.0, 0.0, 1.0, 0.0, 0.0]
        let singular: [Double] = [0.0, 0.0, 0.0, 0.0, 0.0, 0.0]
        for mode in ["clip", "hidden", "auto"] {
            let p = Presenter()
            p.viewport.frame = CGRect(x: 0, y: 0, width: 300, height: 300)
            p.apply(wireBatch([
                ["op": "create", "id": 1, "kind": "view", "style": [
                    "overflow_x": mode, "overflow_y": mode,
                    "transform_origin": [0.0, 0.0], "transform": skew,
                ]],
                ["op": "roots", "ids": [1]],
                ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 100, "h": 100],
            ]))
            XCTAssertEqual(p.root.frame.width, 700, accuracy: 0.01, "overflow=\(mode) translateX(500) skewX(45)")
            p.apply(wireBatch([
                ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 600, "h": 100],
                ["op": "style", "id": 1, "style": [
                    "overflow_x": mode, "overflow_y": mode,
                    "transform_origin": [0.0, 0.0], "transform": shrink,
                ]],
            ]))
            XCTAssertEqual(p.root.frame.width, 300, accuracy: 0.01, "overflow=\(mode) scaleX(0.5)")
            p.apply(wireBatch([
                ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 1000, "h": 100],
                ["op": "style", "id": 1, "style": [
                    "overflow_x": mode, "overflow_y": mode,
                    "transform": singular,
                ]],
            ]))
            XCTAssertEqual(p.root.frame.width, 300, accuracy: 0.01, "overflow=\(mode) scale(0)")
        }
    }

    /// Empty transformed roots add overflow only when their projected bounding
    /// box has positive area, matching Chromium (`100×0` and `0×0` under `skewX`
    /// add nothing; `0×40` under `translateX(500px) skewX(45deg)` reaches 540).
    func testEmptyTransformedRootsFollowProjectedBounds() throws {
        #if os(macOS)
        _ = NSApplication.shared
        #endif
        let skew: [Double] = [1.0, 0.0, 1.0, 1.0, 500.0, 0.0]
        for (w, h, want): (Double, Double, CGFloat) in [(100, 0, 300), (0, 0, 300), (0, 40, 540)] {
            for mode in ["visible", "clip"] {
                let p = Presenter()
                p.viewport.frame = CGRect(x: 0, y: 0, width: 300, height: 300)
                p.apply(wireBatch([
                    ["op": "create", "id": 1, "kind": "view", "style": [
                        "overflow_x": mode, "overflow_y": mode,
                        "transform_origin": [0.0, 0.0], "transform": skew,
                    ]],
                    ["op": "roots", "ids": [1]],
                    ["op": "frame", "id": 1, "x": 0, "y": 0, "w": w, "h": h],
                    ["op": "content", "id": 1, "w": w, "h": h],
                ]))
                XCTAssertEqual(p.root.frame.width, want, accuracy: 0.01, "\(Int(w))x\(Int(h)) overflow=\(mode)")
            }
        }
    }

    /// A root that clips only one axis keeps its visible overflow on the other
    /// axis, clipping descendants on the clipped axis before projecting through
    /// the root's transform, matching Chromium.
    func testOneAxisClippingRootKeepsVisibleAxisOverflow() throws {
        #if os(macOS)
        _ = NSApplication.shared
        #endif
        let skew: [Double] = [1.0, 0.0, 1.0, 1.0, 0.0, 0.0]
        // 100×100 root with `overflow-y: clip; overflow-x: visible`, top-left `skewX(45deg)`
        // and a 250×100 (or 250×200) child draws to x = 250 + 100 = 350 (Chromium: 350×300).
        let p1 = Presenter()
        p1.viewport.frame = CGRect(x: 0, y: 0, width: 300, height: 300)
        p1.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "style": [
                "overflow_x": "visible", "overflow_y": "clip",
                "transform_origin": [0.0, 0.0], "transform": skew,
            ]],
            ["op": "create", "id": 2, "kind": "view", "style": [:]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 100, "h": 100],
            ["op": "frame", "id": 2, "x": 0, "y": 0, "w": 250, "h": 100],
        ]))
        XCTAssertEqual(p1.root.frame.width, 350, accuracy: 0.01, "ovY:clip ovX:visible skewX(45) child 250x100")
        XCTAssertEqual(p1.root.frame.height, 300, accuracy: 0.01)

        // Child extending past clipped Y (250×200) still clips to y <= 100 before skewing -> 350.
        p1.apply(wireBatch([["op": "frame", "id": 2, "x": 0, "y": 0, "w": 250, "h": 200]]))
        XCTAssertEqual(p1.root.frame.width, 350, accuracy: 0.01, "ovY:clip clips child height to 100 before skewX")
        XCTAssertEqual(p1.root.frame.height, 300, accuracy: 0.01)

        // 100×100 root with `overflow-x: clip; overflow-y: visible` and a 50×500 child:
        // untransformed -> 300×500; with `translateX(500px) skewX(45deg)` and published content
        // `[0, 0, 100, 500]` -> 1100×500, matching Chromium.
        let p2 = Presenter()
        p2.viewport.frame = CGRect(x: 0, y: 0, width: 300, height: 300)
        p2.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "style": [
                "overflow_x": "clip", "overflow_y": "visible",
            ]],
            ["op": "create", "id": 2, "kind": "view", "style": [:]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 100, "h": 100],
            ["op": "frame", "id": 2, "x": 0, "y": 0, "w": 50, "h": 500],
        ]))
        XCTAssertEqual(p2.root.frame.width, 300, accuracy: 0.01)
        XCTAssertEqual(p2.root.frame.height, 500, accuracy: 0.01, "ovX:clip ovY:visible keeps y=500")

        p2.apply(wireBatch([
            ["op": "style", "id": 1, "style": [
                "overflow_x": "clip", "overflow_y": "visible",
                "transform_origin": [0.0, 0.0], "transform": [1.0, 0.0, 1.0, 1.0, 500.0, 0.0],
            ]],
            ["op": "content", "id": 1, "w": 100, "h": 500],
        ]))
        XCTAssertEqual(p2.root.frame.width, 1100, accuracy: 0.01, "ovX:clip ovY:visible translateX(500) skewX(45)")
        XCTAssertEqual(p2.root.frame.height, 500, accuracy: 0.01)

        // Switching from `visible/visible` with stale wide `content` to `overflow-x: clip` drops clipped X.
        p2.apply(wireBatch([
            ["op": "style", "id": 1, "style": ["overflow_x": "visible", "overflow_y": "visible"]],
            ["op": "content", "id": 1, "w": 600, "h": 500],
        ]))
        XCTAssertEqual(p2.root.frame.width, 600, accuracy: 0.01)
        p2.apply(wireBatch([
            ["op": "style", "id": 1, "style": ["overflow_x": "clip", "overflow_y": "visible"]],
        ]))
        XCTAssertEqual(p2.root.frame.width, 300, accuracy: 0.01, "stale horizontal content is clipped on overflow-x: clip")
        XCTAssertEqual(p2.root.frame.height, 500, accuracy: 0.01)
    }

    /// Crossing the parent `perspective` eye plane (`perspective=100`, `rotate="y -45deg"`,
    /// `translate_z=80`, `skewX(1deg)`, origins `0 0`) projects the four corners directly
    /// to `100 × 533`, matching Chromium and `Kernel::transformed_overflow_bounds`.
    func testPerspectiveEyePlaneCrossingMatchesChromiumDocumentReach() throws {
        #if os(macOS)
        _ = NSApplication.shared
        #endif
        let skew = tan(1.0 * Double.pi / 180.0)
        let p = Presenter()
        p.viewport.frame = CGRect(x: 0, y: 0, width: 100, height: 100)
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "style": [
                "perspective": 100.0, "perspective_origin": [0.0, 0.0],
            ]],
            ["op": "create", "id": 2, "kind": "view", "style": [
                "transform_origin": [0.0, 0.0],
                "translate_z": 80.0,
                "rotate_axis": [0.0, 1.0, 0.0],
                "transform": [1.0, 0.0, skew, 1.0, 0.0, 0.0],
            ]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 100, "h": 100],
            ["op": "frame", "id": 2, "x": 0, "y": 0, "w": 100, "h": 100],
            ["op": "present", "id": 2, "property": "rotate", "x": -45.0],
            ["op": "content", "id": 1, "x": -139.44, "y": -192.51, "w": 239.44, "h": 725.40],
        ]))
        let root = try XCTUnwrap(p.views[1])
        let reach = root.documentReach(in: p.root)
        XCTAssertEqual(reach.maxX, 100, accuracy: 0.5)
        XCTAssertEqual(reach.maxY, 533, accuracy: 0.5)
        XCTAssertEqual(p.root.frame.width, 100, accuracy: 0.5)
        XCTAssertEqual(p.root.frame.height, 533, accuracy: 0.5)

        // Subpixel perspective (< 1 px) clamps to 1 px (CSS Transforms 2 §4.1):
        // `perspective=0.5px` + `translateZ=0.5px` + `skewX(45deg)` -> 400×200.
        let p2 = Presenter()
        p2.viewport.frame = CGRect(x: 0, y: 0, width: 100, height: 100)
        p2.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "style": [
                "perspective": 0.5, "perspective_origin": [0.0, 0.0],
            ]],
            ["op": "create", "id": 2, "kind": "view", "style": [
                "transform_origin": [0.0, 0.0],
                "translate_z": 0.5,
                "transform": [1.0, 0.0, 1.0, 1.0, 0.0, 0.0],
            ]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 100, "h": 100],
            ["op": "frame", "id": 2, "x": 0, "y": 0, "w": 100, "h": 100],
            ["op": "content", "id": 1, "w": 400, "h": 200],
        ]))
        let root2 = try XCTUnwrap(p2.views[1])
        #if os(macOS)
        XCTAssertEqual(root2.container.layer?.sublayerTransform.m34 ?? 0, -1, accuracy: 1e-6)
        #else
        XCTAssertEqual(root2.container.layer.sublayerTransform.m34, -1, accuracy: 1e-6)
        #endif
        let reach2 = root2.documentReach(in: p2.root)
        XCTAssertEqual(reach2.maxX, 400, accuracy: 0.5)
        XCTAssertEqual(reach2.maxY, 200, accuracy: 0.5)
    }

    #if os(macOS)
    func testDocumentOverflowMatchesConvertUnderOppositeFlipAndBoundsScaling() throws {
        let p = Presenter()
        // Non-flipped document holding a flipped NodeView: coordinate conversion flips Y.
        let unflipped = NSView(frame: NSRect(x: 0, y: 0, width: 200, height: 240))
        let node = NodeView(id: 1, kind: "view", presenter: p)
        node.frame = NSRect(x: 10, y: 20, width: 100, height: 100)
        unflipped.addSubview(node)
        XCTAssertEqual(node.documentOverflow(in: unflipped), node.convert(node.bounds, to: unflipped))

        // Bounds-scaled parent inside flipped document: child bounds scale by 2x into document space.
        let doc = FlippedView(frame: NSRect(x: 0, y: 0, width: 400, height: 200))
        let scaled = NodeView(id: 2, kind: "view", presenter: p)
        scaled.frame = NSRect(x: 0, y: 0, width: 400, height: 200)
        scaled.bounds = NSRect(x: 0, y: 0, width: 200, height: 100)
        let child = NodeView(id: 3, kind: "view", presenter: p)
        child.frame = NSRect(x: 80, y: 0, width: 100, height: 20)
        scaled.addSubview(child)
        doc.addSubview(scaled)
        XCTAssertEqual(child.documentOverflow(in: doc), child.convert(child.bounds, to: doc))

        // Combined bounds scaling and opposite flipping: flipped scaled parent inside unflipped document.
        let unflippedScaledDoc = NSView(frame: NSRect(x: 0, y: 0, width: 400, height: 200))
        let scaled2 = NodeView(id: 4, kind: "view", presenter: p)
        scaled2.frame = NSRect(x: 0, y: 0, width: 400, height: 200)
        scaled2.bounds = NSRect(x: 0, y: 0, width: 200, height: 100)
        let child2 = NodeView(id: 5, kind: "view", presenter: p)
        child2.frame = NSRect(x: 80, y: 0, width: 100, height: 20)
        scaled2.addSubview(child2)
        unflippedScaledDoc.addSubview(scaled2)
        XCTAssertEqual(child2.documentOverflow(in: unflippedScaledDoc), child2.convert(child2.bounds, to: unflippedScaledDoc))
    }
    #endif
}
