#if os(iOS)
@testable import ExactKit
import ExactCore
import UIKit
import XCTest

/// Region bar hit-testing and cached `NodeView.regionBars` count (#3840, LLP 1123 D12).
@MainActor
final class RegionBarHitIOSTests: XCTestCase {
    private var window: UIWindow?

    override func tearDown() {
        window?.isHidden = true
        window = nil
        super.tearDown()
    }

    func testRegionBarOutsideParentTakesTouchWhileOrdinaryChildIsClipped() throws {
        let baseline = NodeView.regionBars
        let p = Presenter()
        defer { p.reset() }
        p.viewport.frame = CGRect(x: 0, y: 0, width: 300, height: 400)
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "view", "style": ["overflow_y": "hidden"]],
            ["op": "create", "id": 3, "kind": "view", "style": ["safe_area_bar": "top region"]],
            ["op": "create", "id": 4, "kind": "button", "handlers": ["press"]],
            ["op": "create", "id": 5, "kind": "view", "handlers": ["press"]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "children", "id": 2, "ids": [3, 5]],
            ["op": "children", "id": 3, "ids": [4]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 300.0, "h": 400.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 60.0, "w": 300.0, "h": 300.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": -44.0, "w": 140.0, "h": 44.0],
            ["op": "frame", "id": 4, "x": 10.0, "y": 4.0, "w": 80.0, "h": 36.0],
            ["op": "frame", "id": 5, "x": 160.0, "y": -44.0, "w": 140.0, "h": 44.0],
        ]))

        let (parent, bar, button, ordinary) = (
            try view(p, 2), try view(p, 3), try view(p, 4), try view(p, 5)
        )
        XCTAssertTrue(bar.isRegionBar)
        XCTAssertFalse(ordinary.isRegionBar)
        XCTAssertEqual(NodeView.regionBars, baseline + 1)

        XCTAssertTrue(parent.hitTest(CGPoint(x: 50, y: -20), with: nil) === button, "region bar child past parent takes touch")
        XCTAssertTrue(parent.hitTest(CGPoint(x: 120, y: -20), with: nil) === bar, "region bar itself past parent takes touch")
        XCTAssertNil(parent.hitTest(CGPoint(x: 220, y: -20), with: nil), "ordinary child outside clipped parent is clipped")
    }

    func testScrollportRegionBarOutsideScrollerHitTestsAndTracksStyleChanges() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "a scrollport bar needs a window") }
        let baseline = NodeView.regionBars
        let window = UIWindow(windowScene: scene)
        window.frame = CGRect(x: 0, y: 0, width: 300, height: 400)
        window.makeKeyAndVisible()
        self.window = window

        let p = Presenter()
        defer { p.reset() }
        p.viewport.frame = window.bounds
        window.addSubview(p.viewport)
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "view", "style": ["overflow_y": "auto"]],
            ["op": "create", "id": 3, "kind": "view", "style": ["safe_area_bar": "top region"]],
            ["op": "create", "id": 4, "kind": "button", "handlers": ["press"]],
            ["op": "create", "id": 5, "kind": "view", "handlers": ["press"]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "children", "id": 2, "ids": [3, 5]],
            ["op": "children", "id": 3, "ids": [4]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 300.0, "h": 400.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 60.0, "w": 300.0, "h": 340.0],
            ["op": "content", "id": 2, "w": 300.0, "h": 1200.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": -44.0, "w": 300.0, "h": 44.0],
            ["op": "frame", "id": 4, "x": 12.0, "y": 4.0, "w": 80.0, "h": 36.0],
            ["op": "frame", "id": 5, "x": 0.0, "y": 0.0, "w": 300.0, "h": 1200.0],
        ]))
        ScrollportBars.set([3], in: p)
        window.layoutIfNeeded()

        let (scroller, bar, button) = (try view(p, 2), try view(p, 3), try view(p, 4))
        let holder = try XCTUnwrap(scroller.scrollportHolder)
        XCTAssertFalse(holder.clipsToBounds)
        XCTAssertEqual(NodeView.regionBars, baseline + 1)

        let windowPoint = bar.convert(CGPoint(x: 40, y: 20), to: window)
        XCTAssertTrue(window.hitTest(windowPoint, with: nil) === button, "scrollport region bar outside scroller takes touch")
        XCTAssertTrue(holder.hitTest(holder.convert(CGPoint(x: 40, y: 20), from: bar), with: nil) === button)

        p.apply(wireBatch([["op": "style", "id": 3, "style": ["safe_area_bar": "top"]]]))
        XCTAssertFalse(bar.isRegionBar)
        XCTAssertTrue(holder.clipsToBounds, "removing region restores holder clipping")
        XCTAssertEqual(NodeView.regionBars, baseline)
        XCTAssertNil(scroller.hitTest(CGPoint(x: 40, y: -24), with: nil))
        XCTAssertNil(holder.hitTest(holder.convert(CGPoint(x: 40, y: 20), from: bar), with: nil))
    }

    func testRegionBarCountTracksStyleTransitions() throws {
        let baseline = NodeView.regionBars
        let p = Presenter()
        defer { p.reset() }
        let node = NodeView(id: 1, kind: "view", presenter: p)

        XCTAssertFalse(node.isRegionBar)
        XCTAssertEqual(NodeView.regionBars, baseline)

        node.style = ["safe_area_bar": .string("region")]
        XCTAssertTrue(node.isRegionBar)
        XCTAssertEqual(NodeView.regionBars, baseline + 1)

        // Staying a region bar across a multi-token update must not double-count.
        node.style = ["safe_area_bar": .string("bottom region")]
        XCTAssertTrue(node.isRegionBar)
        XCTAssertEqual(NodeView.regionBars, baseline + 1)

        // Word boundary: "regional" is not the `region` token.
        node.style = ["safe_area_bar": .string("regional")]
        XCTAssertFalse(node.isRegionBar)
        XCTAssertEqual(NodeView.regionBars, baseline)

        // In-place Dictionary subscript mutations fire `style.didSet`.
        node.style["safe_area_bar"] = .string("top region")
        XCTAssertTrue(node.isRegionBar)
        XCTAssertEqual(NodeView.regionBars, baseline + 1)

        node.style["safe_area_bar"] = nil
        XCTAssertFalse(node.isRegionBar)
        XCTAssertEqual(NodeView.regionBars, baseline)

        // Clearing to an empty style must run before `style.didSet`'s empty-style early return.
        node.style["safe_area_bar"] = .string("region")
        XCTAssertEqual(NodeView.regionBars, baseline + 1)
        node.style = [:]
        XCTAssertFalse(node.isRegionBar)
        XCTAssertEqual(NodeView.regionBars, baseline)

        // Wire batch restyles (on -> off -> on).
        p.apply(wireBatch([["op": "create", "id": 10, "kind": "view", "style": ["safe_area_bar": "region"]]]))
        let wired = try view(p, 10)
        XCTAssertTrue(wired.isRegionBar)
        XCTAssertEqual(NodeView.regionBars, baseline + 1)
        p.apply(wireBatch([["op": "style", "id": 10, "style": [:]]]))
        XCTAssertFalse(wired.isRegionBar)
        XCTAssertEqual(NodeView.regionBars, baseline)
        p.apply(wireBatch([["op": "style", "id": 10, "style": ["safe_area_bar": "leading region"]]]))
        XCTAssertTrue(wired.isRegionBar)
        XCTAssertEqual(NodeView.regionBars, baseline + 1)
    }

    func testDeallocatedRegionBarDecrementsWithoutBreakingRemainingBars() {
        let baseline = NodeView.regionBars
        let p = Presenter()
        defer { p.reset() }

        let parent = NodeView(id: 1, kind: "view", presenter: p)
        parent.style = ["overflow_y": .string("hidden")]
        parent.frame = CGRect(x: 0, y: 60, width: 300, height: 300)

        let kept = NodeView(id: 2, kind: "view", presenter: p)
        kept.style = ["safe_area_bar": .string("region")]
        kept.frame = CGRect(x: 0, y: -44, width: 120, height: 44)
        parent.addSubview(kept)
        XCTAssertEqual(NodeView.regionBars, baseline + 1)

        autoreleasepool {
            let ephemeral = NodeView(id: 3, kind: "view", presenter: p)
            ephemeral.style = ["safe_area_bar": .string("region")]
            XCTAssertEqual(NodeView.regionBars, baseline + 2)
        }
        XCTAssertEqual(NodeView.regionBars, baseline + 1, "main-thread deinit decrements regionBars")
        XCTAssertTrue(kept.isRegionBar)
        XCTAssertTrue(parent.hitTest(CGPoint(x: 40, y: -20), with: nil) === kept, "remaining bar still hit-tests")

        // Off-main deallocation dispatches its decrement back to the main thread.
        final class TransferBox: @unchecked Sendable {
            var view: NodeView?
            init(_ view: NodeView) { self.view = view }
        }
        let mainDropped = DispatchSemaphore(value: 0)
        let bgReleased = expectation(description: "background deinit decrements on main")
        do {
            let holder = TransferBox(NodeView(id: 4, kind: "view", presenter: p))
            holder.view?.style = ["safe_area_bar": .string("region")]
            XCTAssertEqual(NodeView.regionBars, baseline + 2)
            DispatchQueue.global(qos: .userInitiated).async {
                mainDropped.wait()
                autoreleasepool { holder.view = nil }
                // Main is serial FIFO, so this runs after `releaseRegionBar()`'s async decrement.
                DispatchQueue.main.async { bgReleased.fulfill() }
            }
        }
        mainDropped.signal()
        wait(for: [bgReleased], timeout: 5)

        XCTAssertEqual(NodeView.regionBars, baseline + 1, "off-main deinit decrements regionBars on main")
        XCTAssertTrue(parent.hitTest(CGPoint(x: 40, y: -20), with: nil) === kept, "remaining bar still hit-tests after off-main deinit")

        kept.style = [:]
        XCTAssertEqual(NodeView.regionBars, baseline)
    }

    func testHitRegionBarsBypassedWhenZeroRegionBars() throws {
        XCTAssertEqual(NodeView.regionBars, 0, "no leaked region bars from earlier tests")
        let p = Presenter()
        defer { p.reset() }
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "view", "style": ["overflow_y": "hidden"]],
            ["op": "create", "id": 3, "kind": "view", "handlers": ["press"]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "children", "id": 2, "ids": [3]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 300.0, "h": 400.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 60.0, "w": 300.0, "h": 300.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": -44.0, "w": 120.0, "h": 44.0],
        ]))

        let (parent, child) = (try view(p, 2), try view(p, 3))
        let walksAtZero = NodeView.regionBarHitWalksForTests
        XCTAssertNil(parent.hitTest(CGPoint(x: 40, y: -20), with: nil))
        XCTAssertEqual(NodeView.regionBarHitWalksForTests, walksAtZero, "hitRegionBars must be skipped while regionBars == 0")

        // Enabling a region bar activates hitRegionBars; clearing it re-engages the zero-bar bypass.
        child.style = ["safe_area_bar": .string("region")]
        XCTAssertEqual(NodeView.regionBars, 1)
        XCTAssertTrue(parent.hitTest(CGPoint(x: 40, y: -20), with: nil) === child)
        XCTAssertGreaterThan(NodeView.regionBarHitWalksForTests, walksAtZero)

        child.style = [:]
        XCTAssertEqual(NodeView.regionBars, 0)
        let walksAfterClear = NodeView.regionBarHitWalksForTests
        XCTAssertNil(parent.hitTest(CGPoint(x: 40, y: -20), with: nil))
        XCTAssertEqual(NodeView.regionBarHitWalksForTests, walksAfterClear, "bypass returns once regionBars returns to 0")
    }

    func testRecycledRegionBarClearsCountWhileParkedAndRestoresOnReuse() {
        let baseline = NodeView.regionBars
        let p = Presenter()
        defer { p.reset() }

        autoreleasepool {
            let node = NodeView(id: 20, kind: "view", presenter: p)
            node.applyStyle(["safe_area_bar": .string("region")])
            XCTAssertTrue(node.isRegionBar)
            XCTAssertEqual(NodeView.regionBars, baseline + 1)

            // Parking clears the flag and drops the count so parked views do not keep hitRegionBars active.
            node.recycle()
            XCTAssertFalse(node.isRegionBar)
            XCTAssertNil(node.style["safe_area_bar"])
            XCTAssertEqual(NodeView.regionBars, baseline)

            // Reusing the parked view for a new region bar must not be skipped by `skipUnchangedStyle`.
            node.rebind(21)
            node.applyStyle(["safe_area_bar": .string("region")])
            XCTAssertTrue(node.isRegionBar)
            XCTAssertEqual(NodeView.regionBars, baseline + 1)

            // Recycling before final eviction must not cause deinit to double-decrement.
            node.recycle()
            XCTAssertEqual(NodeView.regionBars, baseline)
        }
        XCTAssertEqual(NodeView.regionBars, baseline)
    }

    private func view(_ p: Presenter, _ id: UInt32) throws -> NodeView {
        try XCTUnwrap(p.views[id], "node \(id)")
    }
}
#endif
