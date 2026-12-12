#if os(iOS)
import UIKit
import XCTest
@testable import ExactKit

/// A node's scroller holds the node's children in one content view (`ScrollContent`): UIKit's pass over a scroll view
/// it is moving visits each of the scroll view's direct subviews in every frame.
final class ScrollContentIOSTests: XCTestCase {
    private func scroller(_ p: Presenter, children: Int, handlers: [String] = []) -> NodeView? {
        p.viewport.frame = CGRect(x: 0, y: 0, width: 300, height: 400)
        let ids = (0..<children).map { 10 + $0 }
        p.apply(wireBatch([["op": "create", "id": 1, "kind": "view", "style": ["overflow_y": "auto"], "handlers": handlers]]
            + ids.map { ["op": "create", "id": $0, "kind": "view"] }
            + [["op": "children", "id": 1, "ids": ids], ["op": "roots", "ids": [1]],
               ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 300, "h": 400]]
            + ids.map { ["op": "frame", "id": $0, "x": 0, "y": Double($0 - 10) * 50, "w": 300, "h": 50] }
            + [["op": "content", "id": 1, "w": 300, "h": Double(children) * 50]]))
        return p.views[1]
    }

    func testAScrollersChildrenAreInItsContentViewWhichTakesTheContentsSize() throws {
        let p = Presenter()
        defer { p.reset() }
        let node = try XCTUnwrap(scroller(p, children: 30)), scroll = try XCTUnwrap(node.scroll)
        let content = try XCTUnwrap(scroll.content)
        XCTAssertTrue(node.container === content)
        XCTAssertTrue((10..<40).allSatisfy { p.views[UInt32($0)]?.superview === content }, "every child is in the content view")
        XCTAssertFalse(scroll.subviews.contains { $0 is NodeView }, "and none in the scroll view itself")
        XCTAssertEqual(content.frame, CGRect(origin: .zero, size: scroll.contentSize))
        p.apply(wireBatch([["op": "content", "id": 1, "w": 300, "h": 2000]]))
        XCTAssertEqual(content.frame, CGRect(origin: .zero, size: scroll.contentSize), "it follows the content's size")
        // Never smaller than the port, so UIKit's accessibility, which drops a view with empty bounds, reads its children
        scroll.contentSize = .zero
        XCTAssertEqual(content.frame, CGRect(origin: .zero, size: scroll.bounds.size), "and the port's where the content is smaller")
        // A node that stops scrolling takes its children back; scrolling again, a new scroll view holds them
        p.apply(wireBatch([["op": "style", "id": 1, "style": ["overflow_y": "visible"]]]))
        XCTAssertNil(node.scroll)
        XCTAssertTrue((10..<40).allSatisfy { p.views[UInt32($0)]?.superview === node })
        p.apply(wireBatch([["op": "style", "id": 1, "style": ["overflow_y": "auto"]]]))
        let again = try XCTUnwrap(node.scroll?.content)
        XCTAssertTrue((10..<40).allSatisfy { p.views[UInt32($0)]?.superview === again })
    }

    /// A view UIKit adds beside a scroller's ranked children (a pull-down's highlight, a lift's stand-in) draws over
    /// them, as it did beside them in the scroll view (`keepPlatformViewsOver`).
    func testAViewUIKitAddsBesideRankedChildrenDrawsOverThem() throws {
        let p = Presenter()
        defer { p.reset() }
        let content = try XCTUnwrap(scroller(p, children: 3)?.scroll?.content)
        p.apply(wireBatch([["op": "rank", "id": 11, "rank": 1]]))
        let top = try XCTUnwrap(p.views[11]).layer.zPosition
        XCTAssertGreaterThan(top, 0, "the child is ranked")
        let stand = UIView(frame: CGRect(x: 0, y: 0, width: 50, height: 50))
        content.addSubview(stand)
        XCTAssertGreaterThanOrEqual(stand.layer.zPosition, top)
    }

    /// A pull-to-refresh control, made after the content view, lies under it, as it lay behind the children before.
    func testARefreshControlLiesUnderTheContentView() throws {
        let p = Presenter()
        defer { p.reset() }
        let scroll = try XCTUnwrap(scroller(p, children: 3, handlers: ["refresh"])?.scroll)
        let refresh = try XCTUnwrap(scroll.refreshControl), content = try XCTUnwrap(scroll.content)
        XCTAssertLessThan(try XCTUnwrap(scroll.subviews.firstIndex(of: refresh)), try XCTUnwrap(scroll.subviews.firstIndex(of: content)))
    }

    /// A touch reaches a child the content view holds past its own bounds, as one in a scroll view's content reaches it.
    func testATouchPastTheContentViewsBoundsReachesItsChild() throws {
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 300, height: 400))
        window.makeKeyAndVisible()
        defer { window.isHidden = true }
        let p = Presenter()
        window.addSubview(p.viewport)
        defer { p.reset() }
        let node = try XCTUnwrap(scroller(p, children: 2)), scroll = try XCTUnwrap(node.scroll)
        let content = try XCTUnwrap(scroll.content)
        // The content is the port's height; the second child runs 70 points past its end, which the port shows
        // scrolled past it, as a pull or a bounce does
        p.apply(wireBatch([["op": "frame", "id": 11, "x": 0, "y": 380, "w": 300, "h": 90]]))
        scroll.contentOffset.y = 100
        window.layoutIfNeeded()
        XCTAssertEqual(content.bounds.height, scroll.contentSize.height)
        XCTAssertLessThan(content.bounds.maxY, 450)
        let past = scroll.convert(CGPoint(x: 150, y: 450), to: window)
        XCTAssertTrue(window.hitTest(past, with: nil) === p.views[11])
    }

    /// With UIKit's adjustment off, a scroller hands its safe area to what it holds by place. Through the content view a
    /// child's place is against the content's edges, not the port's, as in a UIKit scroll view whose content is one view:
    /// the first rows and the last keep their insets at every offset, and a row from the middle of the content passing
    /// under a bar takes none of the bar's.
    func testAChildsSafeAreaIsItsPlaceAgainstTheContentsEdges() throws {
        let window = UIWindow(frame: UIScreen.main.bounds)
        let host = UIViewController()
        window.rootViewController = host
        window.makeKeyAndVisible()
        host.additionalSafeAreaInsets = UIEdgeInsets(top: 50, left: 0, bottom: 30, right: 0)
        defer { window.isHidden = true }
        let p = Presenter()
        host.view.addSubview(p.viewport)
        p.viewport.frame = host.view.bounds
        defer { p.reset() }
        let width = Double(host.view.bounds.width), height = Double(host.view.bounds.height), rows = 60
        let ids = (0..<rows).map { 10 + $0 }
        p.apply(wireBatch([["op": "create", "id": 1, "kind": "view", "style": ["overflow_y": "auto"]]]
            + ids.map { ["op": "create", "id": $0, "kind": "view"] }
            + [["op": "children", "id": 1, "ids": ids], ["op": "roots", "ids": [1]],
               ["op": "frame", "id": 1, "x": 0, "y": 0, "w": width, "h": height]]
            + ids.map { ["op": "frame", "id": $0, "x": 0, "y": Double($0 - 10) * 40, "w": width, "h": 40] }
            + [["op": "content", "id": 1, "w": width, "h": Double(rows) * 40]]))
        let scroll = try XCTUnwrap(p.views[1]?.scroll)
        XCTAssertEqual(scroll.contentInsetAdjustmentBehavior, .never)
        window.layoutIfNeeded()
        // The controller adds its 50 and 30 to the insets its window has from the screen
        let safe = host.view.safeAreaInsets
        XCTAssertGreaterThanOrEqual(safe.top, 50)
        XCTAssertGreaterThanOrEqual(safe.bottom, 30)
        var expected: [Int: UIEdgeInsets] = [:]
        for row in 0..<rows {
            let inset = UIEdgeInsets(top: max(0, safe.top - CGFloat(row) * 40), left: safe.left,
                                     bottom: max(0, safe.bottom - CGFloat(rows - 1 - row) * 40), right: safe.right)
            if inset != .zero { expected[row] = inset }
        }
        for offset in [0, 300, scroll.contentSize.height - scroll.bounds.height] {
            scroll.contentOffset.y = offset
            window.layoutIfNeeded()
            XCTAssertEqual(scroll.contentOffset.y, offset)
            var insets: [Int: UIEdgeInsets] = [:]
            for id in ids {
                let inset = try XCTUnwrap(p.views[UInt32(id)]).safeAreaInsets
                if inset != .zero { insets[id - 10] = inset }
            }
            XCTAssertEqual(insets, expected, "at \(offset)")
        }
    }

    /// Reversed overflow (`column-reverse`: children laid out at negative y with `content` op `y < 0`)
    /// opens at CSS scrollTop 0 (bottom / newest), scrolls upward into negative offsets to reach older
    /// items, stops at the newest item with no blank space below it, and keeps the user's position
    /// when older items are added above or the viewport resizes.
    func testColumnReverseScrollerOpensAtNewestAndReachesNegativeOverflow() throws {
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 300, height: 400))
        window.makeKeyAndVisible()
        defer { window.isHidden = true }
        let p = Presenter()
        window.addSubview(p.viewport)
        p.viewport.frame = window.bounds
        defer { p.reset() }
        // 40 items of height 50 in a 400px column-reverse container:
        // newest (index 0, id 10) sits at y = 350..400; oldest (index 39, id 49) at y = -1600..-1550.
        let ids = (0..<40).map { 10 + $0 }
        p.apply(wireBatch([["op": "create", "id": 1, "kind": "view", "style": ["overflow_y": "auto"]]]
            + ids.map { ["op": "create", "id": $0, "kind": "view"] }
            + [["op": "children", "id": 1, "ids": ids], ["op": "roots", "ids": [1]],
               ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 300, "h": 400]]
            + ids.map { i in ["op": "frame", "id": i, "x": 0, "y": 350.0 - Double(i - 10) * 50.0, "w": 300, "h": 50] }
            + [["op": "content", "id": 1, "x": 0, "y": -1600, "w": 300, "h": 2000]]))
        window.layoutIfNeeded()
        let node = try XCTUnwrap(p.views[1]), scroll = try XCTUnwrap(node.scroll)
        let newest = try XCTUnwrap(p.views[10]), oldest = try XCTUnwrap(p.views[49])
        XCTAssertEqual(scroll.contentSize.height, 2000, accuracy: 0.5)
        XCTAssertEqual(scroll.contentShift.y, 1600, accuracy: 0.5)
        // Opens at CSS scrollTop == 0 -> UIKit offset at bottom (1600), newest visible at y = 350..400.
        XCTAssertEqual(scroll.contentOffset.y, 1600, accuracy: 0.5)
        XCTAssertEqual(scroll.contentOffset.y + node.scrollTopInset(scroll), 0, accuracy: 0.5)
        XCTAssertEqual(newest.convert(newest.bounds, to: window).minY, 350, accuracy: 0.5)
        XCTAssertTrue(window.hitTest(CGPoint(x: 150, y: 375), with: nil) === newest)
        // Scrolling downward past newest (positive dy wheel) must not move into blank space.
        Agent.scroll(from: newest, dx: 0, dy: 200)
        XCTAssertEqual(scroll.contentOffset.y, 1600, accuracy: 0.5)
        // Scrolling upward (negative dy wheel) reveals older messages at negative CSS scrollTop.
        Agent.scroll(from: newest, dx: 0, dy: -1600)
        window.layoutIfNeeded()
        XCTAssertEqual(scroll.contentOffset.y, 0, accuracy: 0.5)
        XCTAssertEqual(scroll.contentOffset.y + node.scrollTopInset(scroll), -1600, accuracy: 0.5)
        XCTAssertEqual(oldest.convert(oldest.bounds, to: window).minY, 0, accuracy: 0.5)
        XCTAssertTrue(window.hitTest(CGPoint(x: 150, y: 25), with: nil) === oldest)
        // Programmatic scrollTop = -600 moves to UIKit offset 1000; viewport resize keeps CSS scrollTop = -600.
        p.apply(wireBatch([["op": "props", "id": 1, "set": ["scrollTop": "-600"]]]))
        XCTAssertEqual(scroll.contentOffset.y, 1000, accuracy: 0.5)
        p.apply(wireBatch([["op": "frame", "id": 1, "x": 0, "y": 0, "w": 300, "h": 500],
                           ["op": "content", "id": 1, "x": 0, "y": -1500, "w": 300, "h": 2000]]))
        XCTAssertEqual(scroll.contentOffset.y + node.scrollTopInset(scroll), -600, accuracy: 0.5)
        XCTAssertEqual(scroll.contentOffset.y, 900, accuracy: 0.5)
    }

    /// An RTL horizontal strip keeps its start (CSS scrollLeft == 0) when a fold changes a right or
    /// left UIKit side band before Exact's layout batch updates `contentOrigin.x`, and preserves
    /// non-zero scroll positions away from the start.
    func testRtlStripStaysAtStartAcrossSideBandChangesBeforeLayout() throws {
        let vc = UIViewController()
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 951, height: 300))
        window.rootViewController = vc
        window.makeKeyAndVisible()
        defer { window.isHidden = true }
        let p = Presenter()
        vc.view.addSubview(p.viewport)
        p.viewport.frame = vc.view.bounds
        defer { p.reset() }

        // Start with a 320pt right side band: W=951, iR=320, port=631, content=1200, shift=569.
        vc.additionalSafeAreaInsets = UIEdgeInsets(top: 0, left: 0, bottom: 0, right: 320)
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "style": ["overflow_x": "auto", "direction": "rtl"]],
            ["op": "create", "id": 2, "kind": "view"],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 951.0, "h": 200.0],
            ["op": "frame", "id": 2, "x": 431.0, "y": 0.0, "w": 200.0, "h": 200.0],
            ["op": "content", "id": 1, "x": -569.0, "y": 0.0, "w": 1200.0, "h": 200.0],
        ]))
        let node = try XCTUnwrap(p.views[1]), scroll = try XCTUnwrap(node.scroll)
        scroll.contentInsetAdjustmentBehavior = .always
        vc.view.layoutIfNeeded()
        scroll.contentOffset.x = 569
        scroll.judgeEnd(settledNow: true)
        XCTAssertEqual(scroll.adjustedContentInset.right, 320, accuracy: 0.5)
        XCTAssertEqual(scroll.contentOffset.x + node.scrollLeftInset(scroll), 0, accuracy: 0.5)

        // 1. Right band shrinks 320 -> 84 BEFORE Exact's batch: UIKit clamps offset 569 -> 333.
        vc.additionalSafeAreaInsets = UIEdgeInsets(top: 0, left: 0, bottom: 0, right: 84)
        vc.view.layoutIfNeeded()
        XCTAssertEqual(scroll.adjustedContentInset.right, 84, accuracy: 0.5)
        XCTAssertEqual(scroll.contentOffset.x, 333, accuracy: 0.5)
        XCTAssertEqual(scroll.contentOffset.x + node.scrollLeftInset(scroll), 0, accuracy: 0.5,
                       "shrinking right band before batch must still read CSS scrollLeft == 0, not -236")
        p.apply(wireBatch([["op": "content", "id": 1, "x": -333.0, "y": 0.0, "w": 1200.0, "h": 200.0]]))
        XCTAssertEqual(scroll.contentOffset.x, 333, accuracy: 0.5, "strip stays at its start after batch")
        XCTAssertEqual(scroll.contentOffset.x + node.scrollLeftInset(scroll), 0, accuracy: 0.5)

        // 2. Right band grows back 84 -> 320 BEFORE Exact's batch: resting start stays pinned to 569.
        vc.additionalSafeAreaInsets = UIEdgeInsets(top: 0, left: 0, bottom: 0, right: 320)
        vc.view.layoutIfNeeded()
        XCTAssertEqual(scroll.contentOffset.x, 569, accuracy: 0.5, "growing right band keeps resting RTL strip at start")
        XCTAssertEqual(scroll.contentOffset.x + node.scrollLeftInset(scroll), 0, accuracy: 0.5)
        p.apply(wireBatch([["op": "content", "id": 1, "x": -569.0, "y": 0.0, "w": 1200.0, "h": 200.0]]))
        XCTAssertEqual(scroll.contentOffset.x, 569, accuracy: 0.5)

        // 3. Left band 320 -> 0 BEFORE Exact's batch (W=951, iL=320, iR=0, port=631, shift=569, start=249).
        vc.additionalSafeAreaInsets = UIEdgeInsets(top: 0, left: 320, bottom: 0, right: 0)
        vc.view.layoutIfNeeded()
        scroll.contentOffset.x = 249
        scroll.judgeEnd(settledNow: true)
        XCTAssertEqual(scroll.adjustedContentInset.left, 320, accuracy: 0.5)
        XCTAssertEqual(scroll.contentOffset.x + node.scrollLeftInset(scroll), 0, accuracy: 0.5)
        vc.additionalSafeAreaInsets = .zero
        vc.view.layoutIfNeeded()
        XCTAssertEqual(scroll.contentOffset.x, 249, accuracy: 0.5)
        XCTAssertEqual(scroll.contentOffset.x + node.scrollLeftInset(scroll), 0, accuracy: 0.5,
                       "shrinking left band before batch must still read CSS scrollLeft == 0, not -320")
        p.apply(wireBatch([["op": "content", "id": 1, "x": -249.0, "y": 0.0, "w": 1200.0, "h": 200.0]]))
        XCTAssertEqual(scroll.contentOffset.x, 249, accuracy: 0.5)

        // 4. Scrolled away from start (-100) keeps -100 across left band change.
        vc.additionalSafeAreaInsets = UIEdgeInsets(top: 0, left: 320, bottom: 0, right: 0)
        vc.view.layoutIfNeeded()
        p.apply(wireBatch([["op": "content", "id": 1, "x": -569.0, "y": 0.0, "w": 1200.0, "h": 200.0]]))
        scroll.contentOffset.x = 149 // 249 - 100 -> CSS scrollLeft = -100
        scroll.judgeEnd(settledNow: true)
        XCTAssertEqual(scroll.contentOffset.x + node.scrollLeftInset(scroll), -100, accuracy: 0.5)
        vc.additionalSafeAreaInsets = .zero
        vc.view.layoutIfNeeded()
        XCTAssertEqual(scroll.contentOffset.x + node.scrollLeftInset(scroll), -100, accuracy: 0.5)
        p.apply(wireBatch([["op": "content", "id": 1, "x": -249.0, "y": 0.0, "w": 1200.0, "h": 200.0]]))
        XCTAssertEqual(scroll.contentOffset.x, 149, accuracy: 0.5)
    }
}
#endif
