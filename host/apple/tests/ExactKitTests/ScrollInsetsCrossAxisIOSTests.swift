#if os(iOS)
import UIKit
import XCTest
@testable import ExactKit
@testable import ExactCollections
@testable import ExactGroupedLists

/// Hosted iOS tests for cross-axis layout clearance (`ScrollTerms.crossAxisX`) across
/// vertical windowed collections, zoomable/authored-inset rejections, omitted layout boxes, a route back in the window, and a
/// right-to-left page through a fold.
final class ScrollInsetsCrossAxisIOSTests: XCTestCase {
    private var window: UIWindow?
    private var presenter: Presenter?

    override func tearDown() {
        presenter?.reset()
        presenter = nil
        window?.isHidden = true
        window = nil
        super.tearDown()
    }

    private func makeHostWindow(scene: UIWindowScene, width: CGFloat = 928, height: CGFloat = 844, sideLeft: CGFloat = 320,
                                targetTop: CGFloat = 96, targetBottom: CGFloat = 34)
        -> (window: UIWindow, root: UIViewController, base: UIEdgeInsets, safeMinX: CGFloat, safeMaxX: CGFloat, safeTop: CGFloat, safeBottom: CGFloat, openW: CGFloat, openH: CGFloat) {
        let window = UIWindow(windowScene: scene)
        window.frame = CGRect(x: 0, y: 0, width: width, height: height)
        let root = UIViewController()
        window.rootViewController = root
        window.makeKeyAndVisible()
        self.window = window
        let base = root.view.safeAreaInsets
        root.additionalSafeAreaInsets = UIEdgeInsets(
            top: max(0, targetTop - base.top),
            left: max(0, sideLeft - base.left),
            bottom: max(0, targetBottom - base.bottom),
            right: 0
        )
        root.view.layoutIfNeeded()
        let s = root.view.safeAreaInsets
        return (window, root, base, s.left, s.right, s.top, s.bottom, width - s.left - s.right, height - s.top - s.bottom)
    }

    /// A vertical windowed `CollectionHost` list refits `contentSize.width` when entering and leaving
    /// `crossAxisX` (via `scroll-inset-adjustment: always -> automatic` and `ScrollInsetsIOS.release`)
    /// without clobbering `CollectionHost`'s `totalExtent`-based `contentSize.height`.
    func testVerticalCollectionHostRefitsWidthAcrossCrossAxisModeChanges() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "cross-axis test requires a window") }
        let host = makeHostWindow(scene: scene)
        let p = Presenter()
        presenter = p
        p.viewport.frame = host.root.view.bounds
        host.root.view.addSubview(p.viewport)

        let makeTerms: (Bool) -> [String: Any] = { cross in
            [
                "reach": [Double(host.safeTop), Double(host.safeMaxX), Double(host.safeBottom), Double(host.safeMinX)],
                "reserved": [NSNull(), NSNull(), NSNull(), NSNull()],
                "keyboard": [0, 0, 0, 0],
                "bandReaches": [true, true, true, true],
                "container": [true, true, true, true],
                "crossAxisX": cross,
            ]
        }
        // Node 1 is a vertical windowed list (`totalExtent = 7200`, larger than `content.height = 1200`
        // so any stray `fitScroll()` clobber of height during cross-axis mode changes is immediately visible).
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "list", "style": ["overflow_y": "scroll", "overflow_x": "hidden"]],
            ["op": "create", "id": 2, "kind": "view", "props": ["id": "row0"], "style": [:]],
            ["op": "collections", "items": [["view": 1, "revision": 1, "scrollSequence": 0,
                "count": 100, "totalExtent": 7200, "pending": false,
                "rows": [["view": 2, "root": 2, "epoch": 1, "index": 0]], "correction": NSNull()]]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": Double(host.safeMinX), "y": Double(host.safeTop), "w": Double(host.openW), "h": Double(host.openH)],
            ["op": "frame", "id": 2, "x": 16.0, "y": 0.0, "w": Double(host.openW - 32), "h": 72.0],
            ["op": "content", "id": 1, "w": Double(host.openW), "h": 1200.0],
            ["op": "scrollTerms", "id": 1, "scrollTerms": makeTerms(true)],
        ]))
        host.root.view.layoutIfNeeded()
        // Trigger `CollectionHost.fit` directly so `contentSize.height` reflects `totalExtent = 7200`.
        p.listHost.shift(1, by: 0, extent: 7200, from: nil)
        host.root.view.layoutIfNeeded()

        let sv = try XCTUnwrap(p.views[1]?.scroll)
        let row0 = try XCTUnwrap(p.views[2])
        let winX: (UIView) -> CGFloat = { $0.convert($0.bounds, to: host.window).minX }

        XCTAssertTrue(sv.crossAxisX, "vertical CollectionHost enters crossAxisX")
        XCTAssertEqual(sv.contentSize.width, sv.bounds.width, accuracy: 0.5, "CollectionHost.fit uses bounds.width under crossAxisX")
        XCTAssertEqual(sv.contentSize.height, 7200, accuracy: 0.5, "CollectionHost keeps totalExtent height")
        XCTAssertLessThanOrEqual(sv.contentSize.width + sv.adjustedContentInset.left + sv.adjustedContentInset.right, sv.bounds.width + 0.5)
        XCTAssertEqual(winX(row0), host.safeMinX + 16, accuracy: 0.5)

        // Toggle `scrollTerms.crossAxisX` `true -> false -> true` (no `style`/`collections`/`frame` op):
        // width refits cleanly both ways without clobbering `CollectionHost`'s `totalExtent = 7200` height.
        p.apply(wireBatch([["op": "scrollTerms", "id": 1, "scrollTerms": makeTerms(false)]]))
        host.root.view.layoutIfNeeded()
        XCTAssertFalse(sv.crossAxisX, "crossAxisX=false disables crossAxisX on vertical CollectionHost")
        XCTAssertEqual(sv.contentSize.width, host.openW, accuracy: 0.5, "leaving crossAxisX refits vertical CollectionHost width")
        XCTAssertEqual(sv.contentSize.height, 7200, accuracy: 0.5, "leaving crossAxisX preserves CollectionHost height")
        // Calling `CollectionHost.fit` while out of `crossAxisX` also keeps `openW`.
        p.listHost.shift(1, by: 0, extent: 7200, from: nil)
        XCTAssertEqual(sv.contentSize.width, host.openW, accuracy: 0.5, "CollectionHost.fit uses scrollFloorWidth outside crossAxisX")
        XCTAssertLessThanOrEqual(sv.contentSize.width + sv.adjustedContentInset.left + sv.adjustedContentInset.right, sv.bounds.width + 0.5)
        XCTAssertEqual(winX(row0), host.safeMinX + 16, accuracy: 0.5)

        p.apply(wireBatch([["op": "scrollTerms", "id": 1, "scrollTerms": makeTerms(true)]]))
        host.root.view.layoutIfNeeded()
        XCTAssertTrue(sv.crossAxisX, "crossAxisX=true restores crossAxisX on vertical CollectionHost")
        XCTAssertEqual(sv.contentSize.width, sv.bounds.width, accuracy: 0.5, "re-entering crossAxisX refits width to bounds.width")
        XCTAssertEqual(sv.contentSize.height, 7200, accuracy: 0.5, "re-entering crossAxisX preserves CollectionHost height")
        XCTAssertLessThanOrEqual(sv.contentSize.width + sv.adjustedContentInset.left + sv.adjustedContentInset.right, sv.bounds.width + 0.5)
        XCTAssertEqual(winX(row0), host.safeMinX + 16, accuracy: 0.5)

        // Direct `ScrollInsetsIOS.release` clears `crossAxisX` and refits width without clobbering height.
        ScrollInsetsIOS.release(sv)
        XCTAssertFalse(sv.crossAxisX, "release clears crossAxisX")
        XCTAssertEqual(sv.contentSize.width, host.openW, accuracy: 0.5, "release refits vertical CollectionHost width")
        XCTAssertEqual(sv.contentSize.height, 7200, accuracy: 0.5, "release preserves CollectionHost height")

        // Style round-trip `always -> automatic` also refits width cleanly with zero horizontal range.
        p.apply(wireBatch([["op": "scrollTerms", "id": 1, "scrollTerms": makeTerms(true)]]))
        // The kernel keeps an `always` scroller out of cross-axis mode
        p.apply(wireBatch([
            ["op": "style", "id": 1, "style": ["overflow_y": "scroll", "overflow_x": "hidden", "scroll_inset_adjustment": "always"]],
            ["op": "scrollTerms", "id": 1, "scrollTerms": makeTerms(false)],
        ]))
        host.root.view.layoutIfNeeded()
        XCTAssertFalse(sv.crossAxisX, "always disables crossAxisX on vertical CollectionHost")
        XCTAssertEqual(sv.contentSize.width, host.openW, accuracy: 0.5)
        XCTAssertLessThanOrEqual(sv.contentSize.width + sv.adjustedContentInset.left + sv.adjustedContentInset.right, sv.bounds.width + 0.5)
        p.apply(wireBatch([
            ["op": "style", "id": 1, "style": ["overflow_y": "scroll", "overflow_x": "hidden", "scroll_inset_adjustment": "automatic"]],
            ["op": "scrollTerms", "id": 1, "scrollTerms": makeTerms(true)],
        ]))
        host.root.view.layoutIfNeeded()
        XCTAssertTrue(sv.crossAxisX, "returning to automatic restores crossAxisX")
        XCTAssertEqual(sv.contentSize.width, sv.bounds.width, accuracy: 0.5)
        XCTAssertLessThanOrEqual(sv.contentSize.width + sv.adjustedContentInset.left + sv.adjustedContentInset.right, sv.bounds.width + 0.5)
    }

    /// Scrollers the kernel keeps out of cross-axis mode (zoomable ones, from their first mount, and ones with an authored
    /// side content inset) clear the band with their inset, with `zoom.proxy` over the zoomed child.
    func testZoomableAndAuthoredInsetScrollersClearTheBandWithTheirInset() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "cross-axis test requires a window") }
        let host = makeHostWindow(scene: scene)
        let p = Presenter()
        presenter = p
        p.viewport.frame = host.root.view.bounds
        host.root.view.addSubview(p.viewport)

        let terms: [String: Any] = [
            "reach": [Double(host.safeTop), Double(host.safeMaxX), Double(host.safeBottom), Double(host.safeMinX)],
            "reserved": [NSNull(), NSNull(), NSNull(), NSNull()],
            "keyboard": [0, 0, 0, 0],
            "bandReaches": [true, true, true, true],
            "container": [true, true, true, true],
            "crossAxisX": false,
        ]
        // Initial mount of a zoomable scroller (`min_zoom: 1, max_zoom: 4`), with the terms the kernel gives it
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "style": ["overflow_y": "auto", "overflow_x": "auto", "min_zoom": 1, "max_zoom": 4]],
            ["op": "create", "id": 2, "kind": "view", "props": ["id": "photo"], "style": [:]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": Double(host.safeMinX), "y": Double(host.safeTop), "w": Double(host.openW), "h": Double(host.openH)],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": Double(host.openW), "h": 400.0],
            ["op": "content", "id": 1, "w": Double(host.openW), "h": 400.0],
            ["op": "scrollTerms", "id": 1, "scrollTerms": terms],
        ]))
        host.root.view.layoutIfNeeded()

        let node = try XCTUnwrap(p.views[1])
        let sv = try XCTUnwrap(node.scroll)
        let photo = try XCTUnwrap(p.views[2])
        let proxy = try XCTUnwrap(node.extras?.zoom?.proxy)
        let winX: (UIView) -> CGFloat = { $0.convert($0.bounds, to: host.window).minX }

        XCTAssertFalse(sv.crossAxisX, "zoomable scroller stays out of crossAxisX on initial mount")
        XCTAssertEqual(sv.adjustedContentInset.left, host.safeMinX, accuracy: 0.5)
        XCTAssertEqual(winX(photo), host.safeMinX, accuracy: 0.5, "zoomable child clears side band via contentInset")
        XCTAssertEqual(winX(proxy), host.safeMinX, accuracy: 0.5, "zoom proxy aligns with child in window coordinates")

        // Also check `overflow_x: hidden` with `min_zoom`/`max_zoom` (where `extras?.zoom` is nil) and
        // authored horizontal content inset (`scroll_content_inset_left`).
        p.apply(wireBatch([
            ["op": "create", "id": 10, "kind": "view", "style": ["overflow_y": "scroll", "overflow_x": "hidden", "scroll_content_inset_left": 24]],
            ["op": "create", "id": 11, "kind": "view", "style": [:]],
            ["op": "create", "id": 12, "kind": "view", "style": ["overflow_y": "scroll", "overflow_x": "hidden", "min_zoom": 1, "max_zoom": 4]],
            ["op": "create", "id": 13, "kind": "view", "style": [:]],
            ["op": "children", "id": 10, "ids": [11]],
            ["op": "children", "id": 12, "ids": [13]],
            ["op": "roots", "ids": [1, 10, 12]],
            ["op": "frame", "id": 10, "x": Double(host.safeMinX), "y": Double(host.safeTop), "w": Double(host.openW), "h": Double(host.openH)],
            ["op": "frame", "id": 11, "x": 0.0, "y": 0.0, "w": Double(host.openW), "h": 1400.0],
            ["op": "frame", "id": 12, "x": Double(host.safeMinX), "y": Double(host.safeTop), "w": Double(host.openW), "h": Double(host.openH)],
            ["op": "frame", "id": 13, "x": 0.0, "y": 0.0, "w": Double(host.openW), "h": 1400.0],
            ["op": "content", "id": 10, "w": Double(host.openW), "h": 1400.0],
            ["op": "content", "id": 12, "w": Double(host.openW), "h": 1400.0],
            ["op": "scrollTerms", "id": 10, "scrollTerms": terms],
            ["op": "scrollTerms", "id": 12, "scrollTerms": terms],
        ]))
        host.root.view.layoutIfNeeded()
        let authoredSV = try XCTUnwrap(p.views[10]?.scroll)
        let hiddenZoomSV = try XCTUnwrap(p.views[12]?.scroll)
        XCTAssertFalse(authoredSV.crossAxisX)
        XCTAssertFalse(hiddenZoomSV.crossAxisX)
        XCTAssertEqual(winX(try XCTUnwrap(p.views[11])), host.safeMinX + 24, accuracy: 0.5, "authored inset adds to the band's")
        XCTAssertEqual(winX(try XCTUnwrap(p.views[13])), host.safeMinX, accuracy: 0.5, "zoomable child clears the band")
    }

    /// Direct omitted layout-only boxes (`LayoutHits` and `Agent.flatBox`/`flatLayout`) inside a
    /// cross-passing vertical scroller's `ScrollContent` lie past the cleared band across
    /// unfolded (`320`) and folded (`0`) side bands.
    func testDirectOmittedLayoutBoxHitAndAgentFlatGeometryAlignUnderCrossAxisX() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "cross-axis test requires a window") }
        let host = makeHostWindow(scene: scene)
        let session = ExactApp.shared.makeSession(label: "cross-axis-flat")
        defer { session.destroy() }
        let p = session.presenter
        p.viewport.frame = host.root.view.bounds
        host.root.view.addSubview(p.viewport)

        func outerTerms(_ safeMinX: CGFloat, _ safeMaxX: CGFloat, _ safeTop: CGFloat, _ safeBottom: CGFloat) -> [String: Any] {
            [
                "reach": [Double(safeTop), Double(safeMaxX), Double(safeBottom), Double(safeMinX)],
                "reserved": [NSNull(), NSNull(), NSNull(), NSNull()],
                "keyboard": [0, 0, 0, 0],
                "bandReaches": [true, true, true, true],
                "container": [true, true, true, true],
                "crossAxisX": true,
            ]
        }

        // Node 1: cross-passing vertical scroller with direct omitted layout box `id: 99` at (24, 30, 140, 80)
        // before child `id: 2`.
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "handlers": ["press"], "style": ["overflow_y": "scroll", "overflow_x": "hidden"]],
            ["op": "create", "id": 2, "kind": "view", "props": ["id": "direct-child"], "style": [:]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": Double(host.safeMinX), "y": Double(host.safeTop), "w": Double(host.openW), "h": Double(host.openH)],
            ["op": "frame", "id": 2, "x": 24.0, "y": 140.0, "w": 140.0, "h": 40.0],
            ["op": "content", "id": 1, "w": Double(host.openW), "h": 1400.0],
            ["op": "layoutHits", "id": 1, "boxes": [[2, [24.0, 30.0, 140.0, 80.0], 99]]],
            ["op": "scrollTerms", "id": 1, "scrollTerms": outerTerms(host.safeMinX, host.safeMaxX, host.safeTop, host.safeBottom)],
        ]))
        host.root.view.layoutIfNeeded()

        let scrollerNode = try XCTUnwrap(p.views[1])
        let sv = try XCTUnwrap(scrollerNode.scroll)
        let agent = Agent(session: session)
        let flatNode: [String: Any] = [
            "id": UInt32(99),
            "layoutOnly": ["parent": UInt32(1), "x": 24.0, "y": 30.0, "w": 140.0, "h": 80.0],
        ]

        XCTAssertTrue(sv.crossAxisX)

        // Unfolded (`safeMinX = 320`): `LayoutHits.touched` hits at `safeMinX + 24 + 10`, misses at unshifted `24 + 10`.
        let shiftedHitPoint = CGPoint(x: host.safeMinX + 34, y: host.safeTop + 50)
        let unshiftedMissPoint = CGPoint(x: 34, y: host.safeTop + 50)
        XCTAssertEqual(LayoutHits.touched(scrollerNode, at: shiftedHitPoint)?.id, 99, "unfolded omitted box hits at safeMinX + localX")
        XCTAssertNil(LayoutHits.touched(scrollerNode, at: unshiftedMissPoint), "unfolded omitted box does not hit at unshifted localX")

        let flatBox = try XCTUnwrap(agent.flatBox(flatNode))
        XCTAssertEqual(flatBox.host.container.convert(flatBox.rect, to: host.window).minX, host.safeMinX + 24, accuracy: 0.5,
                       "Agent.flatBox lies past the cleared band")
        let flatLayout = try XCTUnwrap(agent.flatLayout(flatNode))
        let space = try XCTUnwrap(flatLayout["space"] as? [String: Any])
        let winRect = try XCTUnwrap(space["window"] as? [String: Double])
        XCTAssertEqual(winRect["x"] ?? -1, Double(host.safeMinX + 24), accuracy: 0.5, "Agent.flatLayout window.x matches cleared band")
        XCTAssertEqual(winRect["y"] ?? -1, Double(host.safeTop + 30), accuracy: 0.5, "Agent.flatLayout window.y matches cleared band")

        // Fold to `left: 0`: `LayoutHits` and `Agent.flatBox`/`flatLayout` shift cleanly to `foldSafeX + 24`.
        host.window.frame = CGRect(x: 0, y: 0, width: 390, height: 844)
        p.viewport.frame = host.root.view.bounds
        host.root.additionalSafeAreaInsets = UIEdgeInsets(
            top: max(0, 96 - host.base.top), left: 0, bottom: max(0, 34 - host.base.bottom), right: 0
        )
        host.root.view.layoutIfNeeded()
        let fs = host.root.view.safeAreaInsets
        let foldOpenW = 390 - fs.left - fs.right
        p.apply(wireBatch([
            ["op": "frame", "id": 1, "x": Double(fs.left), "y": Double(fs.top), "w": Double(foldOpenW), "h": Double(844 - fs.top - fs.bottom)],
            ["op": "content", "id": 1, "w": Double(foldOpenW), "h": 1400.0],
            ["op": "scrollTerms", "id": 1, "scrollTerms": outerTerms(fs.left, fs.right, fs.top, fs.bottom)],
        ]))
        host.root.view.layoutIfNeeded()

        XCTAssertEqual(LayoutHits.touched(scrollerNode, at: CGPoint(x: fs.left + 34, y: fs.top + 50))?.id, 99, "folded omitted box hits at foldSafeX + localX")
        let foldedFlatBox = try XCTUnwrap(agent.flatBox(flatNode))
        XCTAssertEqual(foldedFlatBox.host.container.convert(foldedFlatBox.rect, to: host.window).minX, fs.left + 24, accuracy: 0.5,
                       "folded Agent.flatBox follows the folded band")
        let foldedLayout = try XCTUnwrap(agent.flatLayout(flatNode))
        let foldedWin = try XCTUnwrap((foldedLayout["space"] as? [String: Any])?["window"] as? [String: Double])
        XCTAssertEqual(foldedWin["x"] ?? -1, Double(fs.left + 24), accuracy: 0.5, "folded Agent.flatLayout window.x matches folded band")
    }

    /// A vertical windowed `CollectionHost` with rows wider than its port preserves horizontal `contentSize.width`
    /// and scroll range across `CollectionHost.fit`, `scrollTerms` updates, and `ScrollInsetsIOS.release`.
    func testWideVerticalCollectionHostKeepsHorizontalScrollRange() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "cross-axis test requires a window") }
        let host = makeHostWindow(scene: scene)
        let p = Presenter()
        presenter = p
        p.viewport.frame = host.root.view.bounds
        host.root.view.addSubview(p.viewport)

        let wideContentW: Double = 1200
        let makeTerms: (Bool) -> [String: Any] = { cross in
            [
                "reach": [Double(host.safeTop), Double(host.safeMaxX), Double(host.safeBottom), Double(host.safeMinX)],
                "reserved": [NSNull(), NSNull(), NSNull(), NSNull()],
                "keyboard": [0, 0, 0, 0],
                "bandReaches": [true, true, true, true],
                "container": [true, true, true, true],
                "crossAxisX": cross,
            ]
        }
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "list", "style": ["overflow_y": "scroll", "overflow_x": "auto"]],
            ["op": "create", "id": 2, "kind": "view", "props": ["id": "wide-row"], "style": [:]],
            ["op": "collections", "items": [["view": 1, "revision": 1, "scrollSequence": 0,
                "count": 80, "totalExtent": 6400, "pending": false,
                "rows": [["view": 2, "root": 2, "epoch": 1, "index": 0]], "correction": NSNull()]]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": Double(host.safeMinX), "y": Double(host.safeTop), "w": Double(host.openW), "h": Double(host.openH)],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": wideContentW, "h": 72.0],
            ["op": "content", "id": 1, "w": wideContentW, "h": 1200.0],
            ["op": "scrollTerms", "id": 1, "scrollTerms": makeTerms(false)],
        ]))
        host.root.view.layoutIfNeeded()
        p.listHost.shift(1, by: 0, extent: 6400, from: nil)
        host.root.view.layoutIfNeeded()

        let sv = try XCTUnwrap(p.views[1]?.scroll)
        XCTAssertFalse(sv.crossAxisX)
        XCTAssertEqual(sv.contentSize.width, CGFloat(wideContentW), accuracy: 0.5, "wide vertical CollectionHost preserves content.width")
        XCTAssertEqual(sv.contentSize.height, 6400, accuracy: 0.5, "wide vertical CollectionHost preserves totalExtent height")
        XCTAssertGreaterThan(sv.contentSize.width + sv.adjustedContentInset.left + sv.adjustedContentInset.right - sv.bounds.width, 500,
                             "wide vertical CollectionHost retains horizontal scroll range")

        // Even if terms toggle `crossAxisX` and back or `ScrollInsetsIOS.release` runs, `scrollContentWidth` keeps 1200.
        p.apply(wireBatch([["op": "scrollTerms", "id": 1, "scrollTerms": makeTerms(true)]]))
        host.root.view.layoutIfNeeded()
        p.listHost.shift(1, by: 0, extent: 6400, from: nil)
        XCTAssertEqual(sv.contentSize.width, CGFloat(wideContentW), accuracy: 0.5, "crossAxisX width formula keeps wide content.width")
        XCTAssertEqual(sv.contentSize.height, 6400, accuracy: 0.5)

        ScrollInsetsIOS.release(sv)
        XCTAssertEqual(sv.contentSize.width, CGFloat(wideContentW), accuracy: 0.5, "release refit keeps wide content.width")
        XCTAssertEqual(sv.contentSize.height, 6400, accuracy: 0.5)
    }

    /// A route a navigation controller shows again, as a pop back to it does, clears the side band for the strips and
    /// the grouped list in it, on its first entry into the window and on its return, and its page keeps its
    /// `scrollTop`.
    func testARouteBackInTheWindowClearsTheSideBandForItsStripsAndGroupedList() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "window re-entry requires a window") }
        // The route's view enters the window as on a pop back to it: a navigation controller shows it again
        // (`setViewControllers`), and UIKit gives it the controller's safe area in its own next layout
        let window = UIWindow(windowScene: scene)
        window.frame = CGRect(x: 0, y: 0, width: 928, height: 844)
        let nav = UINavigationController()
        nav.setNavigationBarHidden(true, animated: false)
        window.rootViewController = nav
        window.makeKeyAndVisible()
        self.window = window
        let route = UIViewController(), other = UIViewController()
        nav.setViewControllers([other], animated: false)
        nav.view.layoutIfNeeded()
        let base = nav.view.safeAreaInsets
        let side: CGFloat = 320
        nav.additionalSafeAreaInsets = UIEdgeInsets(top: max(0, 96 - base.top), left: max(0, side - base.left), bottom: 0, right: 0)
        nav.view.layoutIfNeeded()
        let safeMinX = nav.view.safeAreaInsets.left
        let safeTop = nav.view.safeAreaInsets.top
        let openW = nav.view.bounds.width - safeMinX
        let openH = nav.view.bounds.height - safeTop
        func show(_ controller: UIViewController) {
            nav.setViewControllers([controller], animated: false)
            nav.view.layoutIfNeeded()
        }
        func winX(_ v: UIView) -> CGFloat { v.convert(v.bounds, to: window).minX }

        // A Landmarks-style page built out of the window
        let p = Presenter()
        presenter = p
        p.viewport.frame = nav.view.bounds
        route.view.addSubview(p.viewport)
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "style": ["overflow_y": "scroll", "overflow_x": "hidden"]],
            ["op": "create", "id": 2, "kind": "view", "props": ["id": "column"], "style": [:]],
            ["op": "create", "id": 3, "kind": "view", "props": ["id": "heading"], "style": [:]],
            ["op": "create", "id": 4, "kind": "view", "style": ["overflow_x": "scroll", "overflow_y": "hidden"]],
            ["op": "create", "id": 5, "kind": "view", "props": ["id": "one-card"], "style": [:]],
            ["op": "create", "id": 6, "kind": "view", "style": ["overflow_x": "scroll", "overflow_y": "hidden"]],
            ["op": "create", "id": 7, "kind": "view", "props": ["id": "resting-card"], "style": [:]],
            ["op": "create", "id": 8, "kind": "view", "style": ["overflow_x": "scroll", "overflow_y": "hidden"]],
            ["op": "create", "id": 9, "kind": "view", "props": ["id": "scrolled-card"], "style": [:]],
            ["op": "create", "id": 10, "kind": "view", "props": ["id": "end-card"], "style": [:]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "children", "id": 2, "ids": [3, 4, 6, 8, 10]],
            ["op": "children", "id": 4, "ids": [5]],
            ["op": "children", "id": 6, "ids": [7]],
            ["op": "children", "id": 8, "ids": [9]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": Double(safeMinX), "y": Double(safeTop), "w": Double(openW), "h": Double(openH)],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": Double(openW), "h": 1400.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": Double(openW), "h": 30.0],
            ["op": "frame", "id": 4, "x": 0.0, "y": 44.0, "w": Double(openW), "h": 220.0],
            ["op": "frame", "id": 5, "x": 28.0, "y": 0.0, "w": 240.0, "h": 220.0],
            ["op": "frame", "id": 6, "x": 0.0, "y": 280.0, "w": Double(openW), "h": 220.0],
            ["op": "frame", "id": 7, "x": 28.0, "y": 0.0, "w": 240.0, "h": 220.0],
            ["op": "frame", "id": 8, "x": 0.0, "y": 516.0, "w": Double(openW), "h": 220.0],
            ["op": "frame", "id": 9, "x": 28.0, "y": 0.0, "w": 240.0, "h": 220.0],
            ["op": "frame", "id": 10, "x": 0.0, "y": 1300.0, "w": Double(openW), "h": 100.0],
            ["op": "content", "id": 1, "w": Double(openW), "h": 1400.0],
            ["op": "content", "id": 4, "w": 268.0, "h": 220.0],
            ["op": "content", "id": 6, "w": 1100.0, "h": 220.0],
            ["op": "content", "id": 8, "w": 1100.0, "h": 220.0],
            ["op": "scrollTerms", "id": 1, "scrollTerms": [
                "reach": [Double(safeTop), 0, 0, Double(safeMinX)], "reserved": [NSNull(), NSNull(), NSNull(), NSNull()],
                "keyboard": [0, 0, 0, 0], "bandReaches": [true, true, true, true], "container": [true, true, true, true], "crossAxisX": true,
            ]],
            ["op": "scrollTerms", "id": 4, "scrollTerms": [
                "reach": [0, 0, 0, Double(safeMinX)], "reserved": [NSNull(), NSNull(), NSNull(), NSNull()],
                "keyboard": [0, 0, 0, 0], "bandReaches": [false, true, false, true], "container": [true, true, true, true],
            ]],
            ["op": "scrollTerms", "id": 6, "scrollTerms": [
                "reach": [0, 0, 0, Double(safeMinX)], "reserved": [NSNull(), NSNull(), NSNull(), NSNull()],
                "keyboard": [0, 0, 0, 0], "bandReaches": [false, true, false, true], "container": [true, true, true, true],
            ]],
            ["op": "scrollTerms", "id": 8, "scrollTerms": [
                "reach": [0, 0, 0, Double(safeMinX)], "reserved": [NSNull(), NSNull(), NSNull(), NSNull()],
                "keyboard": [0, 0, 0, 0], "bandReaches": [false, true, false, true], "container": [true, true, true, true],
            ]],
        ]))

        let heading = try XCTUnwrap(p.views[3])
        let oneCardSV = try XCTUnwrap(p.views[4]?.scroll)
        let oneCard = try XCTUnwrap(p.views[5])
        let restingCard = try XCTUnwrap(p.views[7])
        let scrolledSV = try XCTUnwrap(p.views[8]?.scroll)
        let scrolledCard = try XCTUnwrap(p.views[9])

        // Case 1: the route's first entry into the window
        show(route)
        XCTAssertTrue(oneCardSV.writtenWhole)
        XCTAssertEqual(winX(heading), safeMinX, accuracy: 0.5, "first mount heading sits at safeMinX")
        XCTAssertEqual(winX(oneCard), safeMinX + 28, accuracy: 0.5, "first mount 1-card sits at safeMinX + 28")
        XCTAssertEqual(winX(restingCard), safeMinX + 28, accuracy: 0.5, "first mount resting 3-card sits at safeMinX + 28")

        // Case 2: strip 8 scrolled by 100 CSS px; the route leaves the window and comes back
        scrolledSV.contentOffset.x = 100 - scrolledSV.adjustedContentInset.left
        nav.view.layoutIfNeeded()
        XCTAssertEqual(winX(scrolledCard), safeMinX + 28 - 100, accuracy: 0.5)
        show(other)
        show(route)
        XCTAssertEqual(winX(heading), safeMinX, accuracy: 0.5, "re-entry heading sits at safeMinX")
        XCTAssertEqual(winX(oneCard), safeMinX + 28, accuracy: 0.5, "re-entry 1-card sits at safeMinX + 28")
        XCTAssertEqual(winX(restingCard), safeMinX + 28, accuracy: 0.5, "re-entry resting 3-card sits at safeMinX + 28")
        XCTAssertEqual(winX(scrolledCard), safeMinX + 28 - 100, accuracy: 0.5, "re-entry scrolled 3-card preserves scrollLeft")

        // Case 3: the page scrolled to its end; the route leaves the window and comes back
        let pageSV = try XCTUnwrap(p.views[1]?.scroll)
        let endCard = try XCTUnwrap(p.views[10])
        func winY(_ v: UIView) -> CGFloat { v.convert(v.bounds, to: window).minY }
        pageSV.contentOffset.y = pageSV.contentSize.height + pageSV.adjustedContentInset.bottom - pageSV.bounds.height
        nav.view.layoutIfNeeded()
        let endY = winY(endCard)
        show(other)
        show(route)
        XCTAssertEqual(winY(endCard), endY, accuracy: 0.5, "re-entry: the page scrolled to its end keeps its place")

        // Case 4: the page near its end; away from the window a band appears below its box and the kernel reaches the
        // page into it, as a fold does under a pushed route
        pageSV.contentOffset.y -= 50
        nav.view.layoutIfNeeded()
        let nearY = winY(endCard)
        show(other)
        nav.additionalSafeAreaInsets.bottom = max(0, 100 - base.bottom)
        p.apply(wireBatch([
            ["op": "frame", "id": 1, "x": Double(safeMinX), "y": Double(safeTop), "w": Double(openW), "h": Double(openH - 100)],
            ["op": "scrollTerms", "id": 1, "scrollTerms": [
                "reach": [Double(safeTop), 0, 100, Double(safeMinX)], "reserved": [NSNull(), NSNull(), NSNull(), NSNull()],
                "keyboard": [0, 0, 0, 0], "bandReaches": [true, true, true, true], "container": [true, true, true, true], "crossAxisX": true,
            ]],
        ]))
        show(route)
        XCTAssertEqual(winY(endCard), nearY, accuracy: 0.5, "re-entry: the page keeps its place as its reach grew while away")
        nav.additionalSafeAreaInsets.bottom = 0

        // Case 5: a grouped list in the route, first in and back again, aligns its layout margins and its visible
        // inset-grouped cell in window space
        let groupedNode = NodeView(id: 95, kind: "list", presenter: p)
        p.views[95] = groupedNode
        defer { p.views.removeValue(forKey: 95) }
        groupedNode.frame = CGRect(x: safeMinX, y: 0, width: openW, height: nav.view.bounds.height)
        groupedNode.grid = PixelGrid.place(groupedNode.frame, in: .zero, scale: window.screen.scale)
        let listConfig = UICollectionLayoutListConfiguration(appearance: .insetGrouped)
        let grouped = GroupedCollectionView(frame: groupedNode.bounds,
                                            collectionViewLayout: UICollectionViewCompositionalLayout.list(using: listConfig))
        let groupedDataSource = SingleCellCollectionDataSource()
        grouped.register(UICollectionViewListCell.self, forCellWithReuseIdentifier: SingleCellCollectionDataSource.reuseID)
        grouped.dataSource = groupedDataSource
        grouped.listNode = groupedNode
        groupedNode.addSubview(grouped)
        groupedNode.mountNativeScrollView(grouped)
        groupedNode.more.scrollTerms = ScrollInsetsIOS.Terms(reach: [0, 0, 0, safeMinX], reserved: [nil, nil, nil, nil],
                                                             keyboard: [0, 0, 0, 0], bandReaches: [true, true, true, true],
                                                             container: [true, true, true, true])
        p.viewport.removeFromSuperview()
        show(other)
        route.view.addSubview(groupedNode)
        show(route)
        XCTAssertTrue(grouped.writtenWhole)
        XCTAssertEqual(grouped.consumedBand[3], safeMinX, accuracy: 0.5, "GroupedCollectionView consumes side band after layout")
        let firstMarginX = grouped.convert(grouped.layoutMarginsGuide.layoutFrame, to: window).minX
        XCTAssertGreaterThanOrEqual(firstMarginX, safeMinX - 0.5, "GroupedCollectionView layoutMarginsGuide clears side band in window space")
        let firstCell = try XCTUnwrap(grouped.cellForItem(at: IndexPath(item: 0, section: 0)))
        XCTAssertEqual(winX(firstCell), firstMarginX, accuracy: 0.5, "GroupedCollectionView visible cell aligns with side-band layout margin")
        show(other)
        show(route)
        XCTAssertEqual(grouped.consumedBand[3], safeMinX, accuracy: 0.5)
        let reentryMarginX = grouped.convert(grouped.layoutMarginsGuide.layoutFrame, to: window).minX
        let reentryCell = try XCTUnwrap(grouped.cellForItem(at: IndexPath(item: 0, section: 0)))
        XCTAssertGreaterThanOrEqual(reentryMarginX, safeMinX - 0.5, "re-entered GroupedCollectionView layoutMarginsGuide clears side band")
        XCTAssertEqual(winX(reentryCell), reentryMarginX, accuracy: 0.5, "re-entered GroupedCollectionView visible cell clears side band in window space")
        groupedNode.removeFromSuperview()
    }

    /// A page whose content flows from the right keeps clearing a side band with a side inset, as the kernel's terms
    /// say: its right-to-left strips rest at their start on the right and, scrolled to their end, show their last card
    /// beside the band, open, folded and open again. A strip that took the band as its safe area would read its place
    /// from it, and the fold, which takes the band away before the batch, would move it off its start.
    func testARightToLeftPagesStripsKeepTheirStartAndEndBesideTheSideBandThroughAFold() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "cross-axis layout clearance requires a window") }
        let window = UIWindow(windowScene: scene)
        let root = UIViewController()
        window.rootViewController = root
        window.makeKeyAndVisible()
        self.window = window
        let p = Presenter()
        presenter = p
        root.view.addSubview(p.viewport)
        let rtl: [String: Any] = ["direction": "rtl"], strip: [String: Any] = ["overflow_x": "scroll", "overflow_y": "hidden", "direction": "rtl"]
        var created: [[String: Any]] = [
            ["op": "create", "id": 1, "kind": "view", "style": ["overflow_y": "scroll", "overflow_x": "hidden", "direction": "rtl"]],
            ["op": "create", "id": 2, "kind": "view", "style": rtl],
            ["op": "create", "id": 3, "kind": "view", "props": ["id": "heading"], "style": rtl],
            ["op": "create", "id": 4, "kind": "view", "style": strip],
            ["op": "create", "id": 5, "kind": "view", "props": ["id": "one-card"], "style": rtl],
            ["op": "create", "id": 6, "kind": "view", "style": strip],
            ["op": "create", "id": 7, "kind": "view", "props": ["id": "first-card"], "style": rtl],
            ["op": "create", "id": 8, "kind": "view", "props": ["id": "last-card"], "style": rtl],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "children", "id": 2, "ids": [3, 4, 6]],
            ["op": "children", "id": 4, "ids": [5]],
            ["op": "children", "id": 6, "ids": [7, 8]],
            ["op": "roots", "ids": [1]],
        ]
        func terms(_ reach: UIEdgeInsets, page: Bool) -> [String: Any] {
            [
                "reach": [Double(page ? reach.top : 0), Double(reach.right), Double(page ? reach.bottom : 0), Double(reach.left)],
                "reserved": [NSNull(), NSNull(), NSNull(), NSNull()], "keyboard": [0, 0, 0, 0],
                "bandReaches": [page, true, page, true], "container": [true, true, true, true], "crossAxisX": false,
            ]
        }
        // A layout of a window `width` wide with a sidebar's band, `side`, on its left: the page beside the band and
        // reaching into it, as the kernel lays it out. Each card is 240 wide and 28 from its strip's edge; a strip starts
        // at its right edge, and the three-card strip's content is 1100 wide and overflows to the left.
        var safe = UIEdgeInsets.zero
        func layout(width: CGFloat, side: CGFloat) {
            window.frame = CGRect(x: 0, y: 0, width: width, height: 844)
            window.layoutIfNeeded()
            let own = window.safeAreaInsets
            root.additionalSafeAreaInsets = UIEdgeInsets(top: max(0, 96 - own.top), left: max(0, side - own.left), bottom: max(0, 34 - own.bottom), right: 0)
            root.view.layoutIfNeeded()
            p.viewport.frame = root.view.bounds
            safe = root.view.safeAreaInsets
            let w = width - safe.left - safe.right, start = w - 28 - 240
            var batch = created
            created = []
            batch += [
                ["op": "frame", "id": 1, "x": Double(safe.left), "y": Double(safe.top), "w": Double(w), "h": Double(844 - safe.top - safe.bottom)],
                ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": Double(w), "h": 1400.0],
                ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": Double(w), "h": 30.0],
                ["op": "frame", "id": 4, "x": 0.0, "y": 44.0, "w": Double(w), "h": 220.0],
                ["op": "frame", "id": 5, "x": Double(start), "y": 0.0, "w": 240.0, "h": 220.0],
                ["op": "frame", "id": 6, "x": 0.0, "y": 280.0, "w": Double(w), "h": 220.0],
                ["op": "frame", "id": 7, "x": Double(start), "y": 0.0, "w": 240.0, "h": 220.0],
                ["op": "frame", "id": 8, "x": Double(w - 1100 + 28), "y": 0.0, "w": 240.0, "h": 220.0],
                ["op": "content", "id": 1, "w": Double(w), "h": 1400.0],
                ["op": "content", "id": 4, "w": Double(w), "h": 220.0],
                ["op": "content", "id": 6, "x": Double(w - 1100), "y": 0.0, "w": 1100.0, "h": 220.0],
                ["op": "scrollTerms", "id": 1, "scrollTerms": terms(safe, page: true)],
                ["op": "scrollTerms", "id": 4, "scrollTerms": terms(safe, page: false)],
                ["op": "scrollTerms", "id": 6, "scrollTerms": terms(safe, page: false)],
            ]
            p.apply(wireBatch(batch))
            root.view.layoutIfNeeded()
        }
        func box(_ id: UInt32) throws -> CGRect { let v = try XCTUnwrap(p.views[id]); return v.convert(v.bounds, to: window) }
        func check(_ when: String) throws {
            let page = try XCTUnwrap(p.views[1]?.scroll), strip = try XCTUnwrap(p.views[6]?.scroll)
            let end = window.bounds.width - safe.right
            XCTAssertEqual(page.adjustedContentInset.left, safe.left, accuracy: 0.5, "\(when), the page clears the band with its inset")
            XCTAssertEqual(try box(3).minX, safe.left, accuracy: 0.5, "\(when), the heading starts at the band")
            XCTAssertEqual(try box(5).maxX, end - 28, accuracy: 0.5, "\(when), a one-card strip's card rests at its start")
            XCTAssertEqual(try box(7).maxX, end - 28, accuracy: 0.5, "\(when), a strip rests at its start")
            let start = strip.contentOffset.x
            strip.contentOffset.x = -strip.adjustedContentInset.left
            root.view.layoutIfNeeded()
            XCTAssertEqual(try box(8).minX, safe.left + 28, accuracy: 0.5, "\(when), a strip scrolled to its end shows its last card beside the band")
            strip.contentOffset.x = start
            root.view.layoutIfNeeded()
        }
        layout(width: 928, side: 320)
        try check("open")
        layout(width: 390, side: 0)
        try check("folded")
        layout(width: 928, side: 320)
        try check("open again")
    }

    /// A scroller whose side band arrives as a content inset with no reach floors its content width at the port the
    /// insets leave, so fitting content has zero horizontal scroll range, overflowing content scrolls only past the
    /// port, and a Landmarks-style strip reaching into its band keeps its full range.
    func testSideInsetWithoutReachHasZeroRangeWhenContentFitsWhileReachingStripKeepsRange() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "side-inset test requires a window") }
        let window = UIWindow(windowScene: scene)
        window.frame = CGRect(x: 0, y: 0, width: 951, height: 669)
        let root = UIViewController()
        window.rootViewController = root
        window.makeKeyAndVisible()
        self.window = window
        let base = root.view.safeAreaInsets
        let rightBand: CGFloat = 84
        root.additionalSafeAreaInsets = UIEdgeInsets(
            top: 0, left: 0, bottom: 0, right: max(0, rightBand - base.right)
        )
        root.view.layoutIfNeeded()
        let safeRight = root.view.safeAreaInsets.right
        let safeLeft = root.view.safeAreaInsets.left
        let portW = 951 - safeLeft - safeRight

        let p = Presenter()
        presenter = p
        p.viewport.frame = root.view.bounds
        root.view.addSubview(p.viewport)

        let noReachTerms: [String: Any] = [
            "reach": [0, 0, 0, 0], "reserved": [NSNull(), NSNull(), NSNull(), NSNull()],
            "keyboard": [0, 0, 0, 0], "bandReaches": [false, true, false, true],
            "container": [true, true, true, true], "crossAxisX": false,
        ]
        // Node 1: 951pt box covering the right band with no reach, 658pt content (fits inside 951 - 84 = 867pt port).
        // Node 3: 951pt box covering the right band with no reach, 900pt content (overflows 867pt port by 33pt).
        // Node 5: Landmarks-style horizontal strip whose box sits beside a 320pt left band and reaches into it,
        // with 1100pt content (wider than the port) — must keep its full horizontal travel.
        // Node 7: Same reaching strip with 1 fitting card (268pt) — must have zero horizontal range.
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "style": ["overflow_x": "auto", "overflow_y": "hidden"]],
            ["op": "create", "id": 2, "kind": "view"],
            ["op": "create", "id": 3, "kind": "view", "style": ["overflow_x": "auto", "overflow_y": "hidden"]],
            ["op": "create", "id": 4, "kind": "view"],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "children", "id": 3, "ids": [4]],
            ["op": "roots", "ids": [1, 3]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 951.0, "h": 200.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 658.0, "h": 200.0],
            ["op": "content", "id": 1, "w": 658.0, "h": 200.0],
            ["op": "scrollTerms", "id": 1, "scrollTerms": noReachTerms],
            ["op": "frame", "id": 3, "x": 0.0, "y": 220.0, "w": 951.0, "h": 200.0],
            ["op": "frame", "id": 4, "x": 0.0, "y": 0.0, "w": 900.0, "h": 200.0],
            ["op": "content", "id": 3, "w": 900.0, "h": 200.0],
            ["op": "scrollTerms", "id": 3, "scrollTerms": noReachTerms],
        ]))
        root.view.layoutIfNeeded()

        func rangeX(_ sv: UIScrollView) -> CGFloat {
            let i = sv.adjustedContentInset
            let maxX = max(-i.left, sv.contentSize.width + i.right - sv.bounds.width)
            return maxX - (-i.left)
        }

        let fittingSV = try XCTUnwrap(p.views[1]?.scroll)
        let widerSV = try XCTUnwrap(p.views[3]?.scroll)
        XCTAssertEqual(fittingSV.adjustedContentInset.right, safeRight, accuracy: 0.5)
        XCTAssertEqual(fittingSV.contentSize.width, portW, accuracy: 0.5, "fitting content floors at port width, not full bounds")
        XCTAssertEqual(rangeX(fittingSV), 0, accuracy: 0.5, "658pt content in 951pt box under 84pt right band has zero sideways range")
        XCTAssertEqual(widerSV.contentSize.width, 900, accuracy: 0.5)
        XCTAssertEqual(rangeX(widerSV), 900 - portW, accuracy: 0.5, "900pt content scrolls only by overflow past the port")

        // When the right band drops to 0 (fold), contentSize.width refits cleanly and range remains 0.
        root.additionalSafeAreaInsets.right = 0
        root.view.layoutIfNeeded()
        p.apply(wireBatch([["op": "scrollTerms", "id": 1, "scrollTerms": noReachTerms]]))
        root.view.layoutIfNeeded()
        let collapsedSafeRight = root.view.safeAreaInsets.right
        XCTAssertEqual(fittingSV.contentSize.width, 951 - safeLeft - collapsedSafeRight, accuracy: 0.5)
        XCTAssertEqual(rangeX(fittingSV), 0, accuracy: 0.5)

        // Restore a 320pt left sidebar band + 84pt right band and verify Landmarks-style strips reaching into the left band.
        let leftBand: CGFloat = 320
        root.additionalSafeAreaInsets = UIEdgeInsets(
            top: 0, left: max(0, leftBand - base.left), bottom: 0, right: max(0, rightBand - base.right)
        )
        root.view.layoutIfNeeded()
        let s = root.view.safeAreaInsets
        let openW = 951 - s.left - s.right
        let reachTerms: [String: Any] = [
            "reach": [0, Double(s.right), 0, Double(s.left)], "reserved": [NSNull(), NSNull(), NSNull(), NSNull()],
            "keyboard": [0, 0, 0, 0], "bandReaches": [false, true, false, true],
            "container": [true, true, true, true], "crossAxisX": false,
        ]
        p.apply(wireBatch([
            ["op": "create", "id": 5, "kind": "view", "style": ["overflow_x": "scroll", "overflow_y": "hidden"]],
            ["op": "create", "id": 6, "kind": "view"],
            ["op": "create", "id": 7, "kind": "view", "style": ["overflow_x": "scroll", "overflow_y": "hidden"]],
            ["op": "create", "id": 8, "kind": "view"],
            ["op": "children", "id": 5, "ids": [6]],
            ["op": "children", "id": 7, "ids": [8]],
            ["op": "roots", "ids": [5, 7]],
            ["op": "frame", "id": 5, "x": Double(s.left), "y": 0.0, "w": Double(openW), "h": 220.0],
            ["op": "frame", "id": 6, "x": 28.0, "y": 0.0, "w": 1072.0, "h": 220.0],
            ["op": "content", "id": 5, "w": 1100.0, "h": 220.0],
            ["op": "scrollTerms", "id": 5, "scrollTerms": reachTerms],
            ["op": "frame", "id": 7, "x": Double(s.left), "y": 240.0, "w": Double(openW), "h": 220.0],
            ["op": "frame", "id": 8, "x": 28.0, "y": 0.0, "w": 240.0, "h": 220.0],
            ["op": "content", "id": 7, "w": 268.0, "h": 220.0],
            ["op": "scrollTerms", "id": 7, "scrollTerms": reachTerms],
        ]))
        root.view.layoutIfNeeded()

        let reachingWideSV = try XCTUnwrap(p.views[5]?.scroll)
        let reachingFitSV = try XCTUnwrap(p.views[7]?.scroll)
        XCTAssertEqual(reachingWideSV.contentSize.width, 1100, accuracy: 0.5)
        XCTAssertEqual(rangeX(reachingWideSV), 1100 - openW, accuracy: 0.5, "reaching strip keeps its full horizontal scroll range")
        XCTAssertEqual(reachingFitSV.contentSize.width, openW, accuracy: 0.5)
        XCTAssertEqual(rangeX(reachingFitSV), 0, accuracy: 0.5, "fitting reaching strip has zero sideways range")
    }

    /// A right-to-left strip inside a left-to-right cross-axis page (taking a left side band from UIKit)
    /// and a right-to-left strip under a right side band both stay at their start when a fold changes the
    /// band before Exact's batch updates layout.
    func testRtlStripKeepsItsStartWhenFoldChangesLeftOrRightUiKitSideBand() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "cross-axis fold test requires a window") }
        let window = UIWindow(windowScene: scene)
        let root = UIViewController()
        window.rootViewController = root
        window.makeKeyAndVisible()
        self.window = window
        let p = Presenter()
        presenter = p
        root.view.addSubview(p.viewport)
        let stripStyle: [String: Any] = ["overflow_x": "scroll", "overflow_y": "hidden", "direction": "rtl"]
        var created: [[String: Any]] = [
            ["op": "create", "id": 1, "kind": "view", "style": ["overflow_y": "scroll", "overflow_x": "hidden"]],
            ["op": "create", "id": 2, "kind": "view"],
            ["op": "create", "id": 6, "kind": "view", "style": stripStyle],
            ["op": "create", "id": 7, "kind": "view", "style": ["direction": "rtl"]],
            ["op": "create", "id": 8, "kind": "view", "style": ["direction": "rtl"]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "children", "id": 2, "ids": [6]],
            ["op": "children", "id": 6, "ids": [7, 8]],
            ["op": "roots", "ids": [1]],
        ]
        func terms(_ reach: UIEdgeInsets, page: Bool) -> [String: Any] {
            [
                "reach": [Double(page ? reach.top : 0), Double(reach.right), Double(page ? reach.bottom : 0), Double(reach.left)],
                "reserved": [NSNull(), NSNull(), NSNull(), NSNull()], "keyboard": [0, 0, 0, 0],
                "bandReaches": [page, true, page, true], "container": [true, true, true, true], "crossAxisX": page,
            ]
        }
        var safe = UIEdgeInsets.zero
        func layout(width: CGFloat, left: CGFloat, right: CGFloat) {
            window.frame = CGRect(x: 0, y: 0, width: width, height: 844)
            window.layoutIfNeeded()
            let own = window.safeAreaInsets
            root.additionalSafeAreaInsets = UIEdgeInsets(
                top: max(0, 96 - own.top), left: max(0, left - own.left),
                bottom: max(0, 34 - own.bottom), right: max(0, right - own.right)
            )
            root.view.layoutIfNeeded()
            p.viewport.frame = root.view.bounds
            safe = root.view.safeAreaInsets
            let w = width - safe.left - safe.right, start = w - 28 - 240
            var batch = created
            created = []
            batch += [
                ["op": "frame", "id": 1, "x": Double(safe.left), "y": Double(safe.top), "w": Double(w), "h": Double(844 - safe.top - safe.bottom)],
                ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": Double(w), "h": 1200.0],
                ["op": "frame", "id": 6, "x": 0.0, "y": 40.0, "w": Double(w), "h": 220.0],
                ["op": "frame", "id": 7, "x": Double(start), "y": 0.0, "w": 240.0, "h": 220.0],
                ["op": "frame", "id": 8, "x": Double(w - 1100 + 28), "y": 0.0, "w": 240.0, "h": 220.0],
                ["op": "content", "id": 1, "w": Double(w), "h": 1200.0],
                ["op": "content", "id": 6, "x": Double(w - 1100), "y": 0.0, "w": 1100.0, "h": 220.0],
                ["op": "scrollTerms", "id": 1, "scrollTerms": terms(safe, page: true)],
                ["op": "scrollTerms", "id": 6, "scrollTerms": terms(safe, page: false)],
            ]
            p.apply(wireBatch(batch))
            root.view.layoutIfNeeded()
        }
        func box(_ id: UInt32) throws -> CGRect { let v = try XCTUnwrap(p.views[id]); return v.convert(v.bounds, to: window) }
        func checkStart(_ when: String) throws {
            let stripNode = try XCTUnwrap(p.views[6]), strip = try XCTUnwrap(stripNode.scroll)
            let end = window.bounds.width - safe.right
            XCTAssertEqual(strip.contentOffset.x + stripNode.scrollLeftInset(strip), 0, accuracy: 0.5, "\(when): CSS scrollLeft is 0")
            XCTAssertEqual(try box(7).maxX, end - 28, accuracy: 0.5, "\(when): first card stays at start")
        }

        // Left band via cross-axis LTR page: 320 -> 0 -> 320
        layout(width: 928, left: 320, right: 0)
        XCTAssertTrue(try XCTUnwrap(p.views[1]?.scroll).crossAxisX, "LTR page uses cross-axis mode")
        XCTAssertEqual(try XCTUnwrap(p.views[6]?.scroll).safeAreaInsets.left, safe.left, accuracy: 0.5, "RTL strip receives left band via UIKit safe area")
        try checkStart("open left 320")
        layout(width: 390, left: 0, right: 0)
        try checkStart("folded left 0")
        layout(width: 928, left: 320, right: 0)
        try checkStart("reopened left 320")

        // Right band (like Duo): 320 -> 84 -> 320
        layout(width: 951, left: 0, right: 320)
        XCTAssertEqual(try XCTUnwrap(p.views[6]?.scroll).safeAreaInsets.right, safe.right, accuracy: 0.5, "RTL strip receives right band via UIKit safe area")
        try checkStart("open right 320")
        layout(width: 951, left: 0, right: 84)
        try checkStart("folded right 84")
        layout(width: 951, left: 0, right: 320)
        try checkStart("reopened right 320")
    }
}

private final class SingleCellCollectionDataSource: NSObject, UICollectionViewDataSource {
    static let reuseID = "cell"
    func collectionView(_ collectionView: UICollectionView, numberOfItemsInSection section: Int) -> Int { 1 }
    func collectionView(_ collectionView: UICollectionView, cellForItemAt indexPath: IndexPath) -> UICollectionViewCell {
        collectionView.dequeueReusableCell(withReuseIdentifier: Self.reuseID, for: indexPath)
    }
}
#endif
