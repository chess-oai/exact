#if os(iOS)
@testable import ExactCollections
@testable import ExactKit
import UIKit
import XCTest

/// D13's reach for a scroller on iOS (LLP 1123): its scroll view outset past its box by the
/// kernel's reach (`setReach`), with D14's writer holding the insets measured from the reached
/// edge, so the content stays where layout put it. Activation applies the two together; these
/// tests apply them to one scroller.
@MainActor
final class ReachIOSTests: XCTestCase {
    private var window: UIWindow?
    /// The presenter, which its nodes hold weakly.
    private var presenter: Presenter?

    override func tearDown() {
        window = nil
        presenter = nil
        super.tearDown()
    }

    func testReachOutsetsTheScrollViewAndTheWriterKeepsTheContentWhereLayoutPutIt() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "reach and the band are a scene window's") }
        // At the top band's inner side, reaching the window's top, and at the bottom band's,
        // reaching its bottom, wherever the device has that band
        var reached = 0
        for edge in [Place.top, .bottom] {
            let (node, scroll, owner) = try scroller(in: scene, at: edge, clipsX: true)
            let band = edge.band(owner)
            guard band > 0 else { continue }
            reached += 1
            XCTAssertTrue(node.clipsToBounds, "\(edge): the box clips its other axis")
            node.setReach(edge.reach(band))
            XCTAssertEqual(edge == .top ? scroll.frame.minY - node.laidOutBox.minY : scroll.frame.maxY - node.laidOutBox.maxY,
                           edge == .top ? -band : band, "\(edge)")
            XCTAssertFalse(node.clipsToBounds, "\(edge): the box's own clip would cut the reached strip off")
            ScrollInsetsIOS.write(scroll, in: owner, terms: .init(reach: edge.edges(band)), rows: .init())
            owner.layoutIfNeeded()
            XCTAssertEqual(edge == .top ? scroll.safeAreaInsets.top : scroll.safeAreaInsets.bottom, band, accuracy: 0.5, "\(edge): UIKit propagates real safeAreaInsets")
            if edge == .top {
                XCTAssertEqual(scroll.convert(CGPoint.zero, to: node).y, node.laidOutBox.minY, accuracy: 0.5, "the content's top is the box's")
            } else {
                scroll.contentOffset.y = scroll.contentSize.height + scroll.adjustedContentInset.bottom - scroll.bounds.height
                XCTAssertEqual(scroll.convert(CGPoint(x: 0, y: scroll.contentSize.height), to: node).y, node.laidOutBox.maxY, accuracy: 0.5,
                               "the content's end is the box's")
            }
            node.setReach(.zero)
            XCTAssertTrue(node.clipsToBounds, "\(edge): the clip comes back")
        }
        XCTAssertGreaterThan(reached, 0, "the device has a band to reach into")
    }

    func testReachAndTheWriterKeepTheScrollTop() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "reach and the band are a scene window's") }
        // Scrolled 300 into the content and at its end, reach and the writer keep `scrollTop`, and
        // taking reach away keeps it too
        var reached = 0
        for edge in [Place.top, .bottom] {
            for at in ["300", "the end"] {
                let (node, scroll, owner) = try scroller(in: scene, at: edge)
                let band = edge.band(owner)
                guard band > 0 else { continue }
                reached += 1
                let scrollTop = at == "300" ? 300 : scroll.contentSize.height - node.bounds.height
                scroll.contentOffset.y = scrollTop - node.scrollTopInset(scroll)
                node.setReach(edge.reach(band))
                XCTAssertEqual(scroll.contentOffset.y + node.scrollTopInset(scroll), scrollTop, accuracy: 0.5, "\(edge), \(at): reach")
                ScrollInsetsIOS.write(scroll, in: owner, terms: .init(reach: edge.edges(band)), rows: .init())
                XCTAssertEqual(scroll.contentOffset.y + node.scrollTopInset(scroll), scrollTop, accuracy: 0.5, "\(edge), \(at): the writer")
                node.setReach(.zero)
                ScrollInsetsIOS.write(scroll, in: owner, terms: .init(), rows: .init())
                XCTAssertEqual(scroll.contentOffset.y + node.scrollTopInset(scroll), scrollTop, accuracy: 0.5, "\(edge), \(at): taking reach away")
            }
        }
        XCTAssertGreaterThan(reached, 0, "the device has a band to reach into")
    }

    func testReachAndTheWriterKeepAFollowersPlace() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "reach and the band are a scene window's") }
        // A list following its end, short of it by less than the reach, keeps its `scrollTop` as
        // reach and the writer come; at its end it stays at its end
        var reached = 0
        for edge in [Place.top, .bottom] {
            for atEnd in [false, true] {
                let (node, scroll, owner) = try scroller(in: scene, at: edge, props: ["scrollFollowEnd": "true"])
                let band = edge.band(owner)
                guard band > 1 else { continue }
                reached += 1
                let follower = try XCTUnwrap(scroll as? ScrollView)
                let scrollTop = scroll.contentSize.height - node.bounds.height - (atEnd ? 0 : min(20, band / 2))
                scroll.contentOffset.y = scrollTop - node.scrollTopInset(scroll)
                node.setReach(edge.reach(band))
                ScrollInsetsIOS.write(scroll, in: owner, terms: .init(reach: edge.edges(band)), rows: .init())
                if atEnd {
                    XCTAssertEqual(scroll.contentOffset.y, follower.end(under: scroll.adjustedContentInset), accuracy: 0.5, "\(edge): at its end")
                } else {
                    XCTAssertEqual(scroll.contentOffset.y + node.scrollTopInset(scroll), scrollTop, accuracy: 0.5, "\(edge): short of its end")
                }
            }
        }
        XCTAssertGreaterThan(reached, 0, "the device has a band to reach into")
    }

    func testATouchInTheReachedStripReachesTheScrollView() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "reach and the band are a scene window's") }
        var reached = 0
        for edge in [Place.top, .bottom] {
            let (node, scroll, owner) = try scroller(in: scene, at: edge)
            let band = edge.band(owner)
            guard band >= 10 else { continue }
            reached += 1
            let point = { CGPoint(x: 20, y: edge == .top ? node.laidOutBox.minY - band / 2 : node.laidOutBox.maxY + band / 2) }
            XCTAssertFalse(isScroll(node.hitTest(point(), with: nil), scroll), "\(edge): no reach, no touch past the box")
            node.setReach(edge.reach(band))
            XCTAssertTrue(isScroll(node.hitTest(point(), with: nil), scroll), "\(edge)")
        }
        XCTAssertGreaterThan(reached, 0, "the device has a band to reach into")
    }

    func testTheKernelHearsTheScrollPositionPastTheReach() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "reach and the band are a scene window's") }
        let (node, scroll, owner) = try scroller(in: scene, at: .top)
        let band = owner.safeAreaInsets.top
        try XCTSkipIf(band < 1, "no top band to reach into; the side reach test covers the kernel's x")
        var heard: [Double] = []
        node.presenter?.onScrolled = { _, _, y in heard.append(y) }
        node.setReach(Place.top.reach(band))
        ScrollInsetsIOS.write(scroll, in: owner, terms: .init(reach: [band, 0, 0, 0]), rows: .init())
        node.scrollViewDidScroll(scroll)
        XCTAssertEqual(heard.last ?? -1, 0, accuracy: 0.5, "at rest, the top of the content")
        scroll.contentOffset.y += 120
        node.scrollViewDidScroll(scroll)
        XCTAssertEqual(heard.last ?? -1, 120, accuracy: 0.5)
    }

    func testASideReachWithTheWriterKeepsTheContentInTheBoxAndScrollLeftInCSS() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "reach and the band are a scene window's") }
        // 30 on the left and 20 on the right, the writer holding them as `reserved`, as it does
        // for a reach into a side band
        let reach = UIEdgeInsets(top: 0, left: 30, bottom: 0, right: 20)
        let terms = ScrollInsetsIOS.Terms(reach: [0, 20, 0, 30], reserved: [nil, 20, nil, 30])
        // A vertical list: its content is the box's width, so UIKit cannot pan it sideways, and
        // its left is the box's
        let (list, listScroll, listOwner) = try scroller(in: scene, at: .middle)
        list.setReach(reach)
        ScrollInsetsIOS.write(listScroll, in: listOwner, terms: terms, rows: .init())
        XCTAssertEqual([listScroll.frame.minX - list.laidOutBox.minX, listScroll.frame.width], [-30, list.laidOutBox.width + 50])
        XCTAssertEqual(listScroll.contentSize.width, list.laidOutBox.width, accuracy: 0.5)
        XCTAssertEqual(listScroll.contentSize.width + listScroll.adjustedContentInset.left + listScroll.adjustedContentInset.right,
                       listScroll.bounds.width, accuracy: 0.5, "no sideways range")
        XCTAssertEqual(listScroll.convert(CGPoint.zero, to: list).x, list.laidOutBox.minX, accuracy: 0.5, "the content's left is the box's")
        // A scroller of both axes, 2000 wide: CSS `scrollLeft` lies past the left inset, in a write,
        // the `scroll` event, the kernel's position and a touch in the strip
        let (node, scroll, owner) = try scroller(in: scene, at: .middle, wide: true)
        var heard: [Double] = []
        node.presenter?.onScrolled = { _, x, _ in heard.append(x) }
        node.setReach(reach)
        ScrollInsetsIOS.write(scroll, in: owner, terms: terms, rows: .init())
        XCTAssertEqual(node.scrollLeftInset(scroll), 30)
        node.pendingScrollLeft = 100
        node.applyPendingScroll(instant: true)
        XCTAssertEqual(scroll.contentOffset.x, 70, accuracy: 0.5, "a scrollLeft of 100 lies 30 past the inset")
        node.handlers = ["scroll"]
        node.sendScrollEvent()
        XCTAssertEqual([node.lastScrollEvent[0], node.lastScrollEvent[2]], [100, 2000], "scrollLeft and scrollWidth")
        node.scrollViewDidScroll(scroll)
        XCTAssertEqual(heard.last ?? -1, 100, accuracy: 0.5, "the kernel's x")
        XCTAssertTrue(isScroll(node.hitTest(CGPoint(x: node.laidOutBox.minX - 15, y: 100), with: nil), scroll), "a touch in the left strip")
        node.pendingScrollLeft = nil
        node.retainScrollPosition(from: scroll)
        XCTAssertEqual(node.pendingScrollLeft, 100, "the scrollLeft a replaced scroll view carries")
        // Scrolling sideways with content the box's width, the side reach adds no sideways range
        let (fits, fitsScroll, fitsOwner) = try scroller(in: scene, at: .middle, wide: true, width: list.laidOutBox.width)
        fits.setReach(reach)
        ScrollInsetsIOS.write(fitsScroll, in: fitsOwner, terms: terms, rows: .init())
        XCTAssertEqual(fitsScroll.contentSize.width, fits.laidOutBox.width, accuracy: 0.5)
        XCTAssertEqual(fitsScroll.contentSize.width + fitsScroll.adjustedContentInset.left + fitsScroll.adjustedContentInset.right,
                       fitsScroll.bounds.width, accuracy: 0.5, "no sideways range")
    }

    func testReachGoesWithItsScrollView() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "reach and the band are a scene window's") }
        // A scroller with a side reach stops scrolling: its box clips again; scrolling once more, its
        // new scroll view lies at the box until reach is set again
        let (node, _, _) = try scroller(in: scene, at: .middle, clipsX: true)
        node.setReach(UIEdgeInsets(top: 0, left: 30, bottom: 0, right: 20))
        XCTAssertFalse(node.clipsToBounds)
        let scrolling = node.style
        var still = scrolling
        still["overflow_y"] = .string("visible")
        node.applyStyle(still)
        XCTAssertNil(node.scrollView)
        XCTAssertEqual(node.reach, .zero)
        XCTAssertTrue(node.clipsToBounds, "the box clips its other axis again")
        node.applyStyle(scrolling)
        let scroll = try XCTUnwrap(node.scrollView)
        XCTAssertEqual(scroll.frame, node.bounds)
        XCTAssertEqual(node.reach, .zero)
    }

    func testUIKitGivesAReachedScrollersScrollViewItsReachedFrameAndTheNodeItsBox() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "reach and the band are a scene window's") }
        guard Presenter.axRuntimeLoaded else { throw missing("accessibility", "UIKit answers accessibility frames only with its runtime loaded") }
        // A reached scroller's native frame is its scroll view's, which UIKit reports by default, and the node, which is no
        // element, keeps its laid-out box, as `layout` does (D13)
        let (node, scroll, _) = try scroller(in: scene, at: .middle)
        let screen = { (v: UIView, rect: CGRect) in UIAccessibility.convertToScreenCoordinates(rect, in: v) }
        node.setReach(UIEdgeInsets(top: 0, left: 30, bottom: 0, right: 20))
        XCTAssertEqual(scroll.frame.width, node.laidOutBox.width + 50)
        XCTAssertEqual(scroll.accessibilityFrame, screen(scroll, scroll.bounds), "the scroll view, its reached frame")
        XCTAssertEqual(node.accessibilityFrame, screen(node, node.laidOutBox), "the node, its box")
        XCTAssertFalse(node.isAccessibilityElement)
    }

    func testANestedHorizontalScrollerInsideAReachedVerticalScrollerReachesBothSideBands() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "reach and the band are a scene window's") }
        let window = UIWindow(windowScene: scene)
        window.frame = scene.coordinateSpace.bounds
        let root = UIViewController()
        root.additionalSafeAreaInsets = UIEdgeInsets(top: 0, left: 80, bottom: 0, right: 60)
        window.rootViewController = root
        window.makeKeyAndVisible()
        self.window = window
        root.view.layoutIfNeeded()

        let owner = root.view!
        let band = owner.safeAreaInsets
        let safeW = owner.bounds.width - band.left - band.right
        let p = Presenter()
        presenter = p
        p.viewport.frame = owner.bounds
        owner.addSubview(p.viewport)
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "style": ["overflow_y": "scroll", "overflow_x": "auto"]],
            ["op": "create", "id": 2, "kind": "view", "style": ["overflow_x": "scroll", "overflow_y": "hidden"]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": band.left, "y": band.top, "w": safeW, "h": 400],
            ["op": "content", "id": 1, "w": safeW, "h": 2000],
            ["op": "frame", "id": 2, "x": 0, "y": 80, "w": safeW, "h": 140],
            ["op": "content", "id": 2, "w": 2000, "h": 140],
        ]))
        owner.layoutIfNeeded()

        let outerNode = try XCTUnwrap(p.views[1]), outerScroll = try XCTUnwrap(outerNode.scroll)
        let innerNode = try XCTUnwrap(p.views[2]), innerScroll = try XCTUnwrap(innerNode.scroll)
        let sideReach = UIEdgeInsets(top: 0, left: band.left, bottom: 0, right: band.right)
        let outerTerms = ScrollInsetsIOS.Terms(reach: [0, band.right, 0, band.left], bandReaches: [true, true, true, true])
        let innerTerms = ScrollInsetsIOS.Terms(reach: [0, band.right, 0, band.left], bandReaches: [false, true, false, true])

        outerNode.setReach(sideReach)
        ScrollInsetsIOS.write(outerScroll, in: owner, terms: outerTerms, rows: .init())
        innerNode.setReach(sideReach)
        ScrollInsetsIOS.write(innerScroll, in: owner, terms: innerTerms, rows: .init())
        owner.layoutIfNeeded()

        let innerInOwner = innerScroll.convert(innerScroll.bounds, to: owner)
        XCTAssertEqual(innerInOwner.minX, 0, accuracy: 0.5, "nested horizontal scroller reaches the owner's left edge")
        XCTAssertEqual(innerInOwner.maxX, owner.bounds.width, accuracy: 0.5, "nested horizontal scroller reaches the owner's right edge")
        XCTAssertEqual(innerScroll.adjustedContentInset.left, band.left, accuracy: 0.5)
        XCTAssertEqual(innerScroll.adjustedContentInset.right, band.right, accuracy: 0.5)
        XCTAssertEqual(innerScroll.convert(CGPoint.zero, to: owner).x, band.left, accuracy: 0.5, "item 0 rests at the safe area's leading edge")

        // Scrolling the outer vertical scroller never changes the nested scroller's horizontal band overlap
        outerScroll.contentOffset.y += 40
        let liveBand = ScrollInsetsIOS.band(of: innerScroll, in: owner)
        XCTAssertEqual(liveBand[1], band.right, accuracy: 0.5)
        XCTAssertEqual(liveBand[3], band.left, accuracy: 0.5)

        // A touch inside the reached right band hits the nested horizontal scroller, and scrolling horizontally
        // carries item 0 into the left band past the safe area
        let rightMid = innerScroll.convert(CGPoint(x: innerScroll.bounds.maxX - band.right / 2, y: 70), to: window)
        XCTAssertTrue(isScroll(window.hitTest(rightMid, with: nil), innerScroll), "touch in right side band hits the nested horizontal scroller")
        innerScroll.contentOffset.x = 100 - innerScroll.adjustedContentInset.left
        XCTAssertEqual(innerScroll.convert(CGPoint.zero, to: owner).x, band.left - 100, accuracy: 0.5)
    }

    func testTransparentAncestorPassesUIKitSafeAreaToReachedScroller() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "the band is a scene window's safe area") }
        let window = UIWindow(windowScene: scene)
        window.frame = scene.coordinateSpace.bounds
        let root = UIViewController()
        window.rootViewController = root
        window.makeKeyAndVisible()
        self.window = window
        root.view.layoutIfNeeded()
        let area = root.view.safeAreaInsets
        let bandTop = area.top, bandBottom = area.bottom
        try XCTSkipIf(bandTop + bandBottom < 1, "no top or bottom band on this device")
        let p = Presenter()
        presenter = p
        p.viewport.frame = root.view.bounds
        root.view.addSubview(p.viewport)
        let innerH = root.view.bounds.height - bandTop - bandBottom
        let terms: [String: Any] = [
            "reach": [Double(bandTop), 0.0, Double(bandBottom), 0.0],
            "reserved": [NSNull(), NSNull(), NSNull(), NSNull()],
            "keyboard": [0.0, 0.0, 0.0, 0.0],
            "bandReaches": [true, true, true, true],
            "container": [true, true, true, true],
        ]
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "style": [:]],
            ["op": "create", "id": 2, "kind": "view", "style": ["overflow_y": "scroll"]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": Double(bandTop), "w": Double(root.view.bounds.width), "h": Double(innerH)],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": Double(root.view.bounds.width), "h": Double(innerH)],
            ["op": "content", "id": 2, "w": Double(root.view.bounds.width), "h": 2000.0],
            ["op": "scrollTerms", "id": 2, "scrollTerms": terms],
        ]))
        root.view.layoutIfNeeded()
        let ancestor = try XCTUnwrap(p.views[1]), node = try XCTUnwrap(p.views[2]), scroll = try XCTUnwrap(node.scroll)
        // Re-run the writer after UIKit's layout pass delivers the ancestor's propagated safe area.
        node.writeTerms()
        XCTAssertEqual(ancestor.frame.minY, 0, accuracy: 0.5, "transparent ancestor covers top band")
        XCTAssertEqual(ancestor.frame.maxY, root.view.bounds.height, accuracy: 0.5, "transparent ancestor covers bottom band")
        XCTAssertEqual(scroll.safeAreaInsets.top, bandTop, accuracy: 0.5, "UIKit delivers real top safeAreaInsets")
        XCTAssertEqual(scroll.safeAreaInsets.bottom, bandBottom, accuracy: 0.5, "UIKit delivers real bottom safeAreaInsets")
        XCTAssertEqual(scroll.contentInset.top, 0, accuracy: 0.5, "no synthetic top contentInset needed")
        XCTAssertEqual(scroll.contentInset.bottom, 0, accuracy: 0.5, "no synthetic bottom contentInset needed")
        // Transparent ancestor takes no touches of its own outside its laid-out box.
        if bandTop >= 10 {
            XCTAssertFalse(ancestor.hitBounds.contains(CGPoint(x: 20, y: -bandTop / 2)))
        }
    }
    /// Recycling a collection row whose inner scroller carried D13/D14 reach and scroll terms clears those terms,
    /// releases D14 insets without queuing a scroll event on a parked view, keeps the reused child at its window-space
    /// position, and lets direct zero-reach `writeTerms()` place the scroll view (LLP 1123 D13, D14; LLP 1068).
    func testRecycledCollectionRowClearsScrollTermsAndInsets() throws {
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 400))
        let host = UIViewController()
        window.rootViewController = host
        window.makeKeyAndVisible()
        let p = Presenter()
        host.view.addSubview(p.viewport)
        p.viewport.frame = host.view.bounds
        defer { p.reset(); window.isHidden = true }

        p.apply(wireBatch([
            ["op": "collections", "items": [["view": 1, "revision": 1, "scrollSequence": 0, "count": 10,
                "totalExtent": 1200, "rows": [["view": 2, "root": 2, "epoch": 1]], "correction": NSNull()]]],
            ["op": "create", "id": 1, "kind": "list", "style": ["overflow_y": "scroll"]],
            ["op": "create", "id": 2, "kind": "view", "style": [:]],
            ["op": "create", "id": 3, "kind": "scroll", "style": ["overflow_x": "scroll", "overflow_y": "hidden"], "handlers": ["scroll"]],
            ["op": "create", "id": 6, "kind": "view", "style": [:]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "children", "id": 2, "ids": [3]],
            ["op": "children", "id": 3, "ids": [6]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 400.0],
            ["op": "frame", "id": 2, "x": 80.0, "y": 0.0, "w": 240.0, "h": 120.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 240.0, "h": 120.0],
            ["op": "frame", "id": 6, "x": 0.0, "y": 0.0, "w": 60.0, "h": 40.0],
            ["op": "content", "id": 1, "w": 400.0, "h": 1200.0],
            ["op": "content", "id": 3, "w": 1000.0, "h": 120.0],
            ["op": "scrollTerms", "id": 3, "scrollTerms": [
                "reach": [0.0, 0.0, 0.0, 80.0],
                "reserved": [NSNull(), NSNull(), NSNull(), 80.0],
                "keyboard": [0.0, 0.0, 0.0, 0.0],
                "bandReaches": [false, false, false, true],
                "container": [false, false, false, true],
            ]],
        ]))
        let oldRow = try XCTUnwrap(p.views[2]), oldInner = try XCTUnwrap(p.views[3])
        XCTAssertEqual(oldRow.frame, CGRect(x: 0, y: 0, width: 320, height: 120), "wrapper expanded left for reaching inner scroller")
        XCTAssertEqual(oldRow.laidOutOrigin, CGPoint(x: 80, y: 0))
        XCTAssertEqual(oldInner.reach.left, 80)

        // Queue a scroll event before retiring so a stale main-queue callback with the old incarnation is pending
        // when the parked node is reused in the same turn.
        var scrolled: [UInt32] = []
        p.onScroll = { id, _ in scrolled.append(id) }
        defer { p.onScroll = nil }
        oldInner.queueScrollEvent()
        XCTAssertTrue(oldInner.scrollEventQueued)
        var stillQueuedAfterStale = false
        DispatchQueue.main.async { stillQueuedAfterStale = oldInner.scrollEventQueued }

        // Retire the row into `NodePool` (parent destroyed before children, then `children` updated, as the runner emits).
        p.apply(wireBatch([
            ["op": "collections", "items": [["view": 1, "revision": 2, "scrollSequence": 0, "count": 10,
                "totalExtent": 1200, "rows": [], "correction": NSNull()]]],
            ["op": "destroy", "id": 2],
            ["op": "destroy", "id": 3],
            ["op": "destroy", "id": 6],
            ["op": "children", "id": 1, "ids": []],
        ]))
        XCTAssertEqual(p.pool.parks, 1, "the row and its inner scroller parked in NodePool")
        XCTAssertEqual(oldInner.reach, .zero)
        XCTAssertFalse(oldInner.reachGiven)
        XCTAssertNil(oldInner.extras?.scrollTerms, "retired scrollTerms cleared on recycle")
        XCTAssertFalse(oldInner.scrollEventQueued, "releasing D14 insets on a parked scroller does not queue a scroll event")

        // Reuse the parked tree for a new row with no scroll terms and assert visible child placement in the window.
        p.apply(wireBatch([
            ["op": "collections", "items": [["view": 1, "revision": 3, "scrollSequence": 0, "count": 10,
                "totalExtent": 1200, "rows": [["view": 4, "root": 4, "epoch": 1]], "correction": NSNull()]]],
            ["op": "create", "id": 4, "kind": "view", "style": [:]],
            ["op": "create", "id": 5, "kind": "scroll", "style": ["overflow_x": "scroll", "overflow_y": "hidden"], "handlers": ["scroll"]],
            ["op": "create", "id": 7, "kind": "view", "style": [:]],
            ["op": "children", "id": 4, "ids": [5]],
            ["op": "children", "id": 5, "ids": [7]],
            ["op": "children", "id": 1, "ids": [4]],
            ["op": "frame", "id": 4, "x": 80.0, "y": 120.0, "w": 240.0, "h": 120.0],
            ["op": "frame", "id": 5, "x": 0.0, "y": 0.0, "w": 240.0, "h": 120.0],
            ["op": "frame", "id": 7, "x": 0.0, "y": 0.0, "w": 60.0, "h": 40.0],
            ["op": "content", "id": 5, "w": 1000.0, "h": 120.0],
        ]))
        let newRow = try XCTUnwrap(p.views[4]), newInner = try XCTUnwrap(p.views[5]), newItem = try XCTUnwrap(p.views[7])
        let newScroll = try XCTUnwrap(newInner.scroll)
        XCTAssertEqual(p.pool.takes, 1, "the parked tree was taken for the new row")
        XCTAssertTrue(newRow === oldRow)
        XCTAssertTrue(newInner === oldInner)
        XCTAssertEqual(newRow.frame, CGRect(x: 80, y: 120, width: 240, height: 120), "reused wrapper keeps its laid-out frame")
        XCTAssertEqual(newRow.frame, newRow.placedFrame)
        XCTAssertEqual(newRow.laidOutOrigin, .zero)
        XCTAssertEqual(newInner.reach, .zero)
        XCTAssertFalse(newInner.reachGiven)
        XCTAssertNil(newInner.extras?.scrollTerms)
        XCTAssertEqual(newInner.frame, CGRect(x: 0, y: 0, width: 240, height: 120))
        XCTAssertEqual(newScroll.frame, CGRect(x: 0, y: 0, width: 240, height: 120))
        XCTAssertEqual(newScroll.contentInset, .zero, "D14 insets released on recycle")
        XCTAssertEqual(newItem.convert(newItem.bounds, to: window).minX, 80, accuracy: 0.5, "child sits at the reused row's window-space x")
        XCTAssertEqual(newItem.convert(newItem.bounds, to: window).minY, 120, accuracy: 0.5)
        XCTAssertFalse(newInner.scrollEventQueued)

        // Queue a scroll event on the reused row in the same turn and drain the main queue: the stale pre-park
        // callback must not clear `scrollEventQueued` before the reused row's own callback runs, and only row 5 fires.
        newInner.queueScrollEvent()
        XCTAssertTrue(newInner.scrollEventQueued)
        let drained = expectation(description: "queued scroll events drained")
        DispatchQueue.main.async { drained.fulfill() }
        wait(for: [drained], timeout: 2)
        XCTAssertTrue(stillQueuedAfterStale, "stale pre-park async block does not clear scrollEventQueued for the reused row")
        XCTAssertFalse(newInner.scrollEventQueued, "reused row's queued scroll event ran and cleared scrollEventQueued")
        XCTAssertEqual(scrolled, [5], "only the reused row's scroll event delivered")

        // Direct `writeTerms()` with zero-reach terms on a recycled scroller (`!reachGiven && reach == .zero`) still places `sv.frame`.
        newScroll.frame = CGRect(x: -80, y: 0, width: 320, height: 120)
        newInner.more.scrollTerms = ScrollInsetsIOS.Terms(reach: [0, 0, 0, 0], reserved: [nil, nil, nil, nil],
                                                          keyboard: [0, 0, 0, 0], bandReaches: [false, false, false, false],
                                                          container: [false, false, false, false])
        newInner.writeTerms()
        XCTAssertTrue(newInner.reachGiven)
        XCTAssertEqual(newScroll.frame, CGRect(x: 0, y: 0, width: 240, height: 120), "writeTerms places sv when reach is unchanged and not yet given")
        XCTAssertEqual(newItem.convert(newItem.bounds, to: window).minX, 80, accuracy: 0.5)
    }

    /// A plain `ScrollView` reached under a navigation bar keeps its top natively through UIKit's automatic inset
    /// adjustment and slides smoothly when the bar hides and returns animated.
    func testPlainScrollerKeepsTopAndSlidesSmoothlyWhenNavigationBarHidesAndReturns() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "a navigation bar transition requires a scene window") }
        let localWindow = UIWindow(windowScene: scene)
        localWindow.frame = CGRect(x: 0, y: 0, width: 900, height: 700)
        localWindow.traitOverrides.horizontalSizeClass = .regular
        let vc = UIViewController()
        vc.title = "List"
        let nav = UINavigationController(rootViewController: vc)
        let split = UISplitViewController(style: .doubleColumn)
        split.preferredDisplayMode = .oneBesideSecondary
        split.setViewController(nav, for: .primary)
        split.setViewController(UINavigationController(rootViewController: UIViewController()), for: .secondary)
        localWindow.rootViewController = split
        localWindow.makeKeyAndVisible()
        self.window = localWindow
        let p = Presenter()
        defer { p.reset() }
        waitFor("navigation bar lays out its top inset", cap: 5, facts: {
            "bounds=\(vc.view.bounds) winSafe=\(localWindow.safeAreaInsets) vcSafe=\(vc.view.safeAreaInsets) bar=\(nav.navigationBar.frame)"
        }) {
            localWindow.layoutIfNeeded()
            // The split view may already sit below the window's top band.
            // Compare the bar and safe area in the controller's coordinates.
            let bar = nav.navigationBar.convert(nav.navigationBar.bounds, to: vc.view)
            return vc.view.bounds.width > 100 && bar.height > 10
                && abs(vc.view.safeAreaInsets.top - bar.maxY) < 1
        }

        p.viewport.frame = vc.view.bounds
        p.viewport.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        vc.view.addSubview(p.viewport)
        let w = vc.view.bounds.width, h = vc.view.bounds.height, barTop = vc.view.safeAreaInsets.top
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "style": ["overflow_y": "scroll"]],
            ["op": "create", "id": 2, "kind": "view", "style": ["background_color": "#007aff"]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": Double(barTop), "w": Double(w), "h": Double(h - barTop)],
            ["op": "frame", "id": 2, "x": 16.0, "y": 12.0, "w": Double(w - 32), "h": 44.0],
            ["op": "content", "id": 1, "w": Double(w), "h": 2000.0],
            ["op": "scrollTerms", "id": 1, "scrollTerms": [
                "reach": [Double(barTop), 0, 0, 0],
                "reserved": [NSNull(), NSNull(), NSNull(), NSNull()],
                "keyboard": [0, 0, 0, 0],
                "bandReaches": [true, true, true, true],
                "container": [true, true, true, true],
            ]],
        ]))
        nav.view.layoutIfNeeded()
        let node = try XCTUnwrap(p.views[1]), child = try XCTUnwrap(p.views[2]), sv = try XCTUnwrap(node.scroll)
        vc.setContentScrollView(sv, for: .top)
        node.writeTerms()
        nav.view.layoutIfNeeded()
        XCTAssertEqual(sv.contentInset.top, 0, accuracy: 0.5)
        XCTAssertEqual(sv.safeAreaInsets.top, barTop, accuracy: 0.5)
        XCTAssertEqual(sv.contentOffset.y, -sv.adjustedContentInset.top, accuracy: 0.5)

        func childY() -> CGFloat {
            if let pres = child.layer.presentation(), let wPres = localWindow.layer.presentation() {
                return pres.convert(pres.bounds, to: wPres).minY
            }
            return child.convert(child.bounds, to: localWindow).minY
        }

        // Wait until the initial frame has presented the scroller (`Presenter.showed`) so UIKit's bar animation runs.
        waitFor("initial frame shows scroller", cap: 2) { p.showed(node) }

        for hidden in [true, false] {
            let beforeY = childY()
            var ys: [CGFloat] = [beforeY], moved = false, still = 0
            let sampler = ReachEachFrame {
                let y = childY()
                if abs(y - beforeY) > 1 { moved = true }
                let same = ys.last.map { abs($0 - y) <= 0.1 } ?? false
                still = moved && same ? still + 1 : 0
                ys.append(y)
            }
            defer { sampler.stop() }
            nav.setNavigationBarHidden(hidden, animated: true)
            waitFor("navigation bar \(hidden ? "hide" : "show") settles", cap: 5, facts: {
                "vcSafe=\(vc.view.safeAreaInsets.top) svSafe=\(sv.safeAreaInsets.top) adj=\(sv.adjustedContentInset.top) off=\(sv.contentOffset.y) moved=\(moved) still=\(still) last=\(String(describing: ys.last))"
            }) { still >= 8 }
            sampler.stop()
            let afterY = try XCTUnwrap(ys.last)
            if hidden {
                XCTAssertLessThan(afterY, beforeY - 10, "child moved up when bar hid (before=\(beforeY), after=\(afterY))")
            } else {
                XCTAssertGreaterThan(afterY, beforeY + 10, "child moved back down when bar returned (before=\(beforeY), after=\(afterY))")
            }
            XCTAssertEqual(sv.contentOffset.y, -sv.adjustedContentInset.top, accuracy: 0.5, "UIKit natively keeps scroll top when bar \(hidden ? "hides" : "returns")")
            let low = min(beforeY, afterY) + 1, high = max(beforeY, afterY) - 1
            let intermediates = Set(ys.filter { $0 > low && $0 < high }.map { ($0 * 2).rounded() / 2 })
            XCTAssertGreaterThanOrEqual(intermediates.count, 2, "plain scroller slides smoothly when bar \(hidden ? "hides" : "returns") (before=\(beforeY), after=\(afterY), samples=\(ys.prefix(30)))")
        }
    }
    private func isScroll(_ hit: UIView?, _ scroll: UIScrollView) -> Bool {
        hit.map { $0 === scroll || $0.isDescendant(of: scroll) } ?? false
    }

    /// Where a test's scroller lies: at the top band's inner side, at the bottom band's, or 200
    /// below the top band's.
    private enum Place: CustomStringConvertible {
        case top, bottom, middle
        var description: String { self == .top ? "top" : self == .bottom ? "bottom" : "middle" }
        /// The owner's band on this edge.
        func band(_ owner: UIView) -> CGFloat { self == .top ? owner.safeAreaInsets.top : self == .bottom ? owner.safeAreaInsets.bottom : 0 }
        /// A reach of `depth` on this edge, as `setReach` takes it.
        func reach(_ depth: CGFloat) -> UIEdgeInsets {
            UIEdgeInsets(top: self == .top ? depth : 0, left: 0, bottom: self == .bottom ? depth : 0, right: 0)
        }
        /// The same reach as the kernel's terms give it, top right bottom left.
        func edges(_ depth: CGFloat) -> [CGFloat] { [self == .top ? depth : 0, 0, self == .bottom ? depth : 0, 0] }
    }

    /// A presenter in a window of `scene`, its viewport filling the root view, holding scroller 1
    /// at `at`, 500 tall, with content 2000 tall and scrolling sideways too where `wide`, its content
    /// then `width` wide (2000 by default), clipping sideways where `clipsX`, with `props`. The
    /// scroller's node, its scroll view, and the root view, the owner's view here.
    private func scroller(in scene: UIWindowScene, at place: Place, wide: Bool = false, width: CGFloat = 2000, clipsX: Bool = false,
                          props: [String: String] = [:]) throws -> (NodeView, UIScrollView, UIView) {
        let window = UIWindow(windowScene: scene)
        window.frame = scene.coordinateSpace.bounds
        let root = UIViewController()
        window.rootViewController = root
        window.makeKeyAndVisible()
        self.window = window
        root.view.layoutIfNeeded()
        let p = Presenter()
        presenter = p
        p.viewport.frame = root.view.bounds
        root.view.addSubview(p.viewport)
        let area = root.view.safeAreaInsets
        let y = place == .bottom ? root.view.bounds.height - area.bottom - 500 : area.top + (place == .top ? 0 : 200)
        let overflow: [String: Any] = ["overflow_y": "scroll", "overflow_x": wide ? "scroll" : clipsX ? "hidden" : "visible"]
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "props": props, "style": overflow],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": y, "w": root.view.bounds.width, "h": 500],
            ["op": "content", "id": 1, "w": wide ? width : root.view.bounds.width, "h": 2000],
        ]))
        root.view.layoutIfNeeded()
        let node = try XCTUnwrap(p.views[1]), scroll = try XCTUnwrap(node.scroll)
        XCTAssertEqual(node.convert(CGPoint.zero, to: root.view).y, y, accuracy: 0.5, "the box is where layout put it")
        return (node, scroll, root.view)
    }

    /// `NodePool.atRest(_:)` refuses to park rows whose inner scroller is running an authored smooth
    /// scroll, follow-end animation, collection correction animation, or UIKit scroll animation.
    func testNodePoolRejectsAnimatingInnerScrollers() throws {
        func makePresenter() throws -> (UIWindow, Presenter, NodeView, ScrollView) {
            let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 320, height: 400))
            let host = UIViewController()
            window.rootViewController = host
            window.makeKeyAndVisible()
            let p = Presenter()
            host.view.addSubview(p.viewport)
            p.viewport.frame = host.view.bounds
            p.apply(wireBatch([
                ["op": "collections", "items": [["view": 1, "revision": 1, "scrollSequence": 0, "count": 10,
                    "totalExtent": 1200, "rows": [["view": 2, "root": 2, "epoch": 1]], "correction": NSNull()]]],
                ["op": "create", "id": 1, "kind": "list", "style": ["overflow_y": "scroll"]],
                ["op": "create", "id": 2, "kind": "view", "style": [:]],
                ["op": "create", "id": 3, "kind": "scroll", "style": ["overflow_x": "scroll", "overflow_y": "hidden"]],
                ["op": "children", "id": 2, "ids": [3]],
                ["op": "children", "id": 1, "ids": [2]],
                ["op": "roots", "ids": [1]],
                ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 320.0, "h": 400.0],
                ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 320.0, "h": 120.0],
                ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 320.0, "h": 120.0],
                ["op": "content", "id": 1, "w": 320.0, "h": 1200.0],
                ["op": "content", "id": 3, "w": 1000.0, "h": 120.0],
            ]))
            window.layoutIfNeeded()
            let inner = try XCTUnwrap(p.views[3]), scroll = try XCTUnwrap(inner.scroll)
            return (window, p, inner, scroll)
        }
        func retire(_ p: Presenter) {
            p.apply(wireBatch([
                ["op": "destroy", "id": 2],
                ["op": "destroy", "id": 3],
                ["op": "children", "id": 1, "ids": []],
            ]))
        }

        let cases: [(String, (Presenter, NodeView, ScrollView) -> Void)] = [
            ("authoredScrollAnimating", { _, inner, _ in inner.authoredScrollAnimating = true }),
            ("followingEndAnimated", { _, inner, _ in inner.followingEndAnimated = true }),
            ("collections.animating", { p, inner, _ in p.listHost.beginAnimation(inner.id, to: CGPoint(x: 200, y: 0)) }),
            ("scrollsItself", { _, _, sv in
                sv.setContentOffset(CGPoint(x: 200, y: 0), animated: true)
                XCTAssertTrue(sv.scrollsItself, "animated setContentOffset must mark scrollsItself in a live window")
            }),
        ]
        for (name, arm) in cases {
            let (window, p, inner, sv) = try makePresenter()
            defer { p.reset(); window.isHidden = true }
            arm(p, inner, sv)
            retire(p)
            XCTAssertEqual(p.pool.parks, 0, "NodePool must not park an inner scroller while \(name) is active")
        }

        let (window, p, _, _) = try makePresenter()
        defer { p.reset(); window.isHidden = true }
        retire(p)
        XCTAssertEqual(p.pool.parks, 1, "an inner scroller at rest still parks in NodePool")
    }

    /// `NodeView.recycleScroll()`, `ScrollView.resetForRecycle()`, and `ScrollInsetsIOS.release(_:)` clear
    /// padding-edge masks, queued rewrites, non-D14 insets and adjustment behavior, and scroll-animation flags.
    func testNodePoolRecycleScrollResetsPaddingRewriteNonD14InsetsAndAnimationFlags() throws {
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 320, height: 400))
        let host = UIViewController()
        window.rootViewController = host
        window.makeKeyAndVisible()
        let p = Presenter()
        host.view.addSubview(p.viewport)
        p.viewport.frame = host.view.bounds
        defer { p.reset(); window.isHidden = true }

        p.apply(wireBatch([
            ["op": "collections", "items": [["view": 1, "revision": 1, "scrollSequence": 0, "count": 10,
                "totalExtent": 1200, "rows": [["view": 2, "root": 2, "epoch": 1]], "correction": NSNull()]]],
            ["op": "create", "id": 1, "kind": "list", "style": ["overflow_y": "scroll"]],
            ["op": "create", "id": 2, "kind": "view", "style": [:]],
            ["op": "create", "id": 3, "kind": "scroll", "style": ["overflow_x": "scroll", "overflow_y": "hidden", "border_width_top": 3,
                                                                    "border_radius_top_left": 12]],
            ["op": "children", "id": 2, "ids": [3]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 320.0, "h": 400.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 320.0, "h": 120.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 320.0, "h": 120.0],
            ["op": "content", "id": 1, "w": 320.0, "h": 1200.0],
            ["op": "content", "id": 3, "w": 1000.0, "h": 120.0],
        ]))
        let inner = try XCTUnwrap(p.views[3]), sv = try XCTUnwrap(inner.scroll)
        inner.layer.displayIfNeeded()
        // Verify `ScrollInsetsIOS.release` clears a queued layout rewrite on a D14-claimed scroller.
        let wrote = ScrollInsetsIOS.write(sv, in: host.view, terms: .init(), rows: .init())
        XCTAssertTrue(wrote)
        sv.scheduleRewrite()
        XCTAssertTrue(sv.isRewriteOwed)
        ScrollInsetsIOS.release(sv)
        XCTAssertFalse(sv.isRewriteOwed, "ScrollInsetsIOS.release must clear rewriteOwed")
        XCTAssertFalse(sv.writtenWhole)

        // Dirty non-D14 insets, adjustment behavior, padding clip, queued rewrite, and scroll-animation flags.
        sv.contentInset = UIEdgeInsets(top: 12, left: 4, bottom: 8, right: 6)
        sv.verticalScrollIndicatorInsets = UIEdgeInsets(top: 9, left: 0, bottom: 5, right: 0)
        sv.horizontalScrollIndicatorInsets = UIEdgeInsets(top: 0, left: 7, bottom: 0, right: 3)
        sv.contentInsetAdjustmentBehavior = .always
        sv.automaticallyAdjustsScrollIndicatorInsets = false
        sv.implicitRevealRoom = 24
        // Its scroll view at the padding box, masked by an edge its layer can't say (one rounded corner)
        XCTAssertTrue(sv.hasPaddingClip, "bordered scroll view carries a paddingClip mask")
        XCTAssertEqual(sv.portInset.top, 3, accuracy: 0.5)
        XCTAssertEqual(sv.paddingInset, .zero, "its indicators are inside the padding box already")
        inner.followsEndAfterInteraction = true
        inner.more.pendingScrollTransfer = true
        inner.heldSize = CGSize(width: 1000, height: 120)
        inner.toTopBegan = 42
        inner.scrollWritten = 0x0F

        // Retire into NodePool while at rest.
        p.apply(wireBatch([
            ["op": "collections", "items": [["view": 1, "revision": 2, "scrollSequence": 0, "count": 10,
                "totalExtent": 1200, "rows": [], "correction": NSNull()]]],
            ["op": "destroy", "id": 2],
            ["op": "destroy", "id": 3],
            ["op": "children", "id": 1, "ids": []],
        ]))
        XCTAssertEqual(p.pool.parks, 1)
        XCTAssertFalse(sv.hasPaddingClip)
        XCTAssertNil(sv.layer.mask)
        XCTAssertEqual(sv.paddingInset, .zero)
        XCTAssertEqual(sv.portInset, .zero, "a parked scroll view is at no padding box")
        XCTAssertEqual(sv.layer.cornerRadius, 0)
        XCTAssertFalse(sv.isRewriteOwed)
        XCTAssertEqual(sv.contentInset, .zero)
        XCTAssertEqual(sv.verticalScrollIndicatorInsets, .zero)
        XCTAssertEqual(sv.horizontalScrollIndicatorInsets, .zero)
        XCTAssertEqual(sv.contentInsetAdjustmentBehavior, .never)
        XCTAssertTrue(sv.automaticallyAdjustsScrollIndicatorInsets)
        XCTAssertEqual(sv.implicitRevealRoom, 0)
        XCTAssertFalse(inner.followsEndAfterInteraction)
        XCTAssertFalse(inner.followingEndAnimated)
        XCTAssertFalse(inner.authoredScrollAnimating)
        XCTAssertFalse(inner.extras?.pendingScrollTransfer ?? false)
        XCTAssertNil(inner.heldSize)
        XCTAssertNil(inner.toTopBegan)
        XCTAssertNil(inner.scrollWritten)
    }

    /// Moving the scroll view off and back onto its padding box (`ScrollView.portInset`) inside
    /// `placePreparedScroll(_:)` and `writeTerms()` must not synchronously fire a stale `rewrite?()` with the previous
    /// `ScrollTerms` before `writeTermsInsets` runs; its indicators need no border inset at the padding box.
    func testPaddingInsetDoesNotFireStaleRewriteDuringTermsReachSettlement() throws {
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 300, height: 400))
        let host = UIViewController()
        window.rootViewController = host
        window.makeKeyAndVisible()
        host.view.ordinaryBand = UIEdgeInsets(top: 60, left: 0, bottom: 0, right: 0)
        defer { host.view.ordinaryBand = nil }
        let p = Presenter()
        host.view.addSubview(p.viewport)
        p.viewport.frame = host.view.bounds
        defer { p.reset(); window.isHidden = true }

        func termsOp(reach: Double, reserved: Double?) -> [String: Any] {
            ["op": "scrollTerms", "id": 1, "scrollTerms": [
                "reach": [reach, 0.0, 0.0, 0.0],
                "reserved": [reserved as Any? ?? NSNull(), NSNull(), NSNull(), NSNull()],
                "keyboard": [0.0, 0.0, 0.0, 0.0],
                "bandReaches": [true, true, true, true],
                "container": [true, true, true, true],
            ]]
        }

        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "style": ["overflow_y": "scroll", "border_width_top": 2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 60.0, "w": 300.0, "h": 240.0],
            ["op": "content", "id": 1, "w": 300.0, "h": 1000.0],
            termsOp(reach: 0, reserved: nil),
        ]))
        let node = try XCTUnwrap(p.views[1]), scroll = try XCTUnwrap(node.scroll)
        XCTAssertEqual(scroll.portInset.top, 2, accuracy: 0.5)
        XCTAssertEqual(scroll.paddingInset, .zero)
        XCTAssertTrue(scroll.writtenWhole)

        // 1. Batched `placePreparedScroll` -> `finishTerms` path (growing reach 0 -> 60 clears paddingInset).
        var staleRewrites = 0
        let previousBatchRewrite = scroll.rewrite
        scroll.rewrite = { staleRewrites += 1; previousBatchRewrite?() }
        p.apply(wireBatch([
            ["op": "frame", "id": 1, "x": 0.0, "y": 60.0, "w": 300.0, "h": 240.0],
            termsOp(reach: 60, reserved: 90),
        ]))
        XCTAssertEqual(staleRewrites, 0, "placePreparedScroll must suppress a stale rewrite before finishTerms")
        XCTAssertEqual(scroll.portInset, .zero, "a reaching scroll view is at the border box")
        XCTAssertEqual(scroll.adjustedContentInset.top, 90, accuracy: 0.5)

        // 2. Direct `writeTerms()` path (shrinking reach 60 -> 0 restores paddingInset).
        staleRewrites = 0
        let previousDirectRewrite = scroll.rewrite
        scroll.rewrite = { staleRewrites += 1; previousDirectRewrite?() }
        node.more.scrollTerms = ScrollTerms(reach: [0, 0, 0, 0], reserved: [nil, nil, nil, nil],
                                            keyboard: [0, 0, 0, 0], bandReaches: [true, true, true, true],
                                            container: [true, true, true, true])
        XCTAssertTrue(node.writeTerms())
        XCTAssertEqual(staleRewrites, 0, "writeTerms must suppress a stale rewrite before writeTermsInsets")
        XCTAssertEqual(scroll.portInset.top, 2, accuracy: 0.5)
        XCTAssertEqual(scroll.verticalScrollIndicatorInsets.top, 0, accuracy: 0.5)

        // 3. Standalone border change outside terms settlement still triggers `rewrite` immediately.
        p.apply(wireBatch([
            ["op": "style", "id": 1, "style": ["overflow_y": "scroll", "border_width_top": 6]],
        ]))
        XCTAssertEqual(scroll.portInset.top, 6, accuracy: 0.5)
        XCTAssertEqual(scroll.frame.minY, 6, accuracy: 0.5, "a standalone border change moves the scroll view")
        XCTAssertEqual(scroll.verticalScrollIndicatorInsets.top, 0, accuracy: 0.5)
    }
}

/// Runs `body` on each display frame until `stop`, which ends the display link's hold on it.
private final class ReachEachFrame: NSObject {
    private let body: () -> Void
    private var link: CADisplayLink?
    init(_ body: @escaping () -> Void) {
        self.body = body
        super.init()
        link = CADisplayLink(target: self, selector: #selector(tick))
        link?.add(to: .main, forMode: .common)
    }
    @objc private func tick() { body() }
    func stop() { link?.invalidate(); link = nil }
    deinit { link?.invalidate() }
}
#endif
