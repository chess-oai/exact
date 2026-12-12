#if os(iOS)
import UIKit
import XCTest
@testable import ExactKit
@testable import ExactNavigation
@testable import ExactCollections
import ExactGroupedLists

/// LLP 1130: a page with no native container keeps the area it is laid out
/// in, the view less its safe area, and is drawn in a viewport that takes
/// the whole view, so it scrolls under the status bar and the home
/// indicator; a scroller at the area's top and foot reaches into those bands
/// with its content where it was and its `scrollTop` unchanged.
final class PageEdgesIOSTests: XCTestCase {
    private var window: UIWindow?
    private var host: UIViewController?
    private var sessions: [ExactSession] = []

    override func tearDown() {
        for session in sessions { session.destroy() }
        sessions = []
        window?.isHidden = true
        window = nil
        host = nil
        super.tearDown()
    }

    private func until(_ what: String, _ seconds: Double = 5, _ done: () -> Bool) {
        let deadline = Date().addingTimeInterval(seconds)
        while !done(), Date() < deadline { RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.02)) }
        XCTAssertTrue(done(), what)
    }

    /// `scripts/fixtures/page-edges.contract` in a window of the test host's
    /// scene, the screen's size, so its safe area is the device's.
    private func fixture(_ key: String = "PAGE_EDGES") throws -> (ExactSession, ExactView) {
        let plan = try fixturePlan(key)
        let session = ExactApp.shared.makeSession(label: "page-edges")
        sessions.append(session)
        let view = ExactView(session: session)
        let host = UIViewController()
        let scene = try XCTUnwrap(UIApplication.shared.connectedScenes.first as? UIWindowScene)
        let window = UIWindow(windowScene: scene)
        window.rootViewController = host
        window.makeKeyAndVisible()
        host.view.addSubview(view)
        self.window = window
        self.host = host
        XCTAssertNil(session.boot(plan: plan, size: window.bounds.size).error)
        view.frame = host.view.bounds
        view.layoutIfNeeded()
        until("the page is laid out") { (try? node(session, "list"))?.scrollView != nil }
        view.fit()
        return (session, view)
    }

    private func node(_ session: ExactSession, _ testId: String) throws -> NodeView {
        try XCTUnwrap(session.presenter.views.values.first { $0.props["testId"] == testId }, "no \(testId)")
    }

    /// A scroller whose overflow clips (`overflow-x: hidden` beside `overflow-y: scroll`) leaves the clip
    /// to its scroll view while its reach draws the scroll view past the scroller's box (LLP 1123 D13): the
    /// scroller's own clip would cut the reach, and the edge effect in it, off at its top. A restyle and a
    /// layout transition keep that. A text makes no scroll view and keeps its clip: its lines are drawn in its own layer.
    func testAReachingScrollerLeavesItsClipToItsScrollView() throws {
        let p = Presenter()
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "style": ["overflow_x": "hidden", "overflow_y": "scroll"]],
            ["op": "create", "id": 2, "kind": "text", "props": ["text": "A long status line"], "style": ["overflow_x": "hidden", "overflow_y": "auto"]],
            ["op": "roots", "ids": [1, 2]],
            ["op": "frame", "id": 1, "x": 0, "y": 56, "w": 300, "h": 200],
            ["op": "content", "id": 1, "w": 300, "h": 1000],
            ["op": "frame", "id": 2, "x": 0, "y": 0, "w": 100, "h": 22],
        ]))
        let text = try XCTUnwrap(p.views[2])
        XCTAssertNil(text.scrollView, "text paragraphs clip without creating a scroll view")
        text.setReach(UIEdgeInsets(top: 56, left: 0, bottom: 0, right: 0))
        XCTAssertTrue(text.clipsToBounds, "a reaching text still clips its lines")
        let node = try XCTUnwrap(p.views[1]), scroll = try XCTUnwrap(node.scroll)
        XCTAssertTrue(node.clipsToBounds)
        let band = UIEdgeInsets(top: 56, left: 0, bottom: 0, right: 0)
        node.setReach(band)
        XCTAssertFalse(node.clipsToBounds)
        XCTAssertTrue(scroll.clipsToBounds)
        XCTAssertEqual(scroll.frame.minY - node.laidOutBox.minY, -56)
        XCTAssertEqual(scroll.convert(scroll.bounds, to: node.superview).minY, 0)
        node.syncScroll()
        XCTAssertFalse(node.clipsToBounds, "a restyle keeps the reach's clip off")
        node.setReach(.zero)
        XCTAssertTrue(node.clipsToBounds, "a scroller with no reach clips again")
        // A layout transition's surface clips the scroll view in the node's place; as it ends the node clips or not by the band it then has
        for after in [band, .zero] {
            node.layoutResize = CGSize(width: 0, height: 20)
            node.applySurface()
            XCTAssertFalse(node.clipsToBounds)
            node.setReach(after)
            XCTAssertFalse(node.clipsToBounds, "the surface keeps the clip while it lasts")
            node.layoutResize = .zero
            node.applySurface()
            XCTAssertEqual(node.clipsToBounds, after == .zero)
        }
    }

    func testThePageKeepsItsAreaAndIsDrawnPastIt() throws {
        guard UIApplication.shared.connectedScenes.first is UIWindowScene else { throw missing("scene", "the status bar and the safe area are a scene window's") }
        let (session, view) = try fixture()
        let p = session.presenter, safe = view.safeAreaInsets
        XCTAssertGreaterThan(safe.top + safe.bottom, 0, "the test host's window has a status bar or a home indicator")
        XCTAssertEqual(p.viewport.frame, view.bounds, "the viewport takes the whole view")
        XCTAssertEqual(p.viewportSize, view.bounds.inset(by: safe).size, "the kernel lays the page out in its area, as before")
        XCTAssertEqual(p.pageMargins.top, safe.top)
        XCTAssertEqual(p.pageMargins.bottom, safe.bottom)
        XCTAssertEqual(p.root.frame.minY, safe.top, "the document starts at the area's top")
        XCTAssertEqual(p.viewport.contentSize.height, view.bounds.height, accuracy: 0.5, "a page that fits its area does not scroll")
        XCTAssertEqual(p.viewport.contentOffset, .zero, "and rests at offset zero, its scrollTop")
        let top = try node(session, "list-top")
        XCTAssertEqual(top.convert(top.bounds, to: nil).minY, safe.top, accuracy: 0.5, "the content shows where it did")
    }

    func testAnEmptyResizeRefitsTheDocument() throws {
        guard hostedWindowScene() != nil else { throw missing("scene", "an embedded page resizes inside a scene's safe area") }
        let (session, view) = try fixture("FIXED_PAGE")
        let p = session.presenter
        let origin = CGPoint(x: view.safeAreaInsets.left + 20, y: view.safeAreaInsets.top + 20)
        view.frame = CGRect(origin: origin, size: CGSize(width: 300, height: 500))
        view.fit()
        waitForActivation(session)
        XCTAssertEqual(p.pageMargins, .zero, "the embedded view is inside the safe area")
        XCTAssertEqual(p.root.bounds.size, view.bounds.size)
        XCTAssertEqual(p.viewport.contentSize, view.bounds.size)
        let list = try node(session, "list")
        XCTAssertEqual(list.bounds.size, CGSize(width: 100, height: 100))
        for size in [CGSize(width: 200, height: 300), CGSize(width: 300, height: 500)] {
            let applied = session.appliedBatches
            view.frame.size = size
            view.fit()
            XCTAssertEqual(session.appliedBatches, applied, "the fixed root produces no runtime operations")
            XCTAssertEqual(p.pageMargins, .zero, "the margins did not change")
            XCTAssertEqual(list.bounds.size, CGSize(width: 100, height: 100))
            XCTAssertEqual(p.root.bounds.size, size, "the document follows the viewport")
            XCTAssertEqual(p.viewport.contentSize, size, "a fitting page has no blank scroll range")
        }
    }

    func testAnEmptyResizeRefitsTheEdgeBands() throws {
        guard hostedWindowScene() != nil else { throw missing("scene", "the home indicator's band belongs to a scene window") }
        let (session, view) = try fixture("FIXED_PAGE")
        let p = session.presenter, host = try XCTUnwrap(host?.view)
        let bottom = host.safeAreaInsets.bottom
        XCTAssertGreaterThan(bottom, 0, "the window has a home indicator")
        func resize(_ height: CGFloat) {
            view.frame = CGRect(x: 20, y: host.bounds.maxY - height - bottom, width: 200, height: height + bottom)
            view.fit()
        }
        resize(300)
        waitForActivation(session)
        let list = try node(session, "list")
        let margins = p.pageMargins
        XCTAssertEqual(margins, UIEdgeInsets(top: 0, left: 0, bottom: bottom, right: 0))
        XCTAssertEqual(list.reach.bottom, 0)
        for height: CGFloat in [100, 300] {
            // The resize is the person's act; the fixed root's layout stands, and the runtime's one operation is the
            // scroller's reach, which the kernel gives (LLP 1123 D13)
            let applied = session.appliedOps
            resize(height)
            XCTAssertEqual(session.appliedOps, applied + 1, "the fixed root produces only its scroller's reach")
            XCTAssertEqual(p.pageMargins, margins, "the margins did not change")
            XCTAssertEqual(p.root.bounds.size, CGSize(width: 200, height: height))
            XCTAssertEqual(p.viewport.contentSize, view.bounds.size)
            XCTAssertEqual(list.reach.bottom, height == 100 ? bottom : 0, accuracy: 0.5, "only a scroller at the page's foot reaches into its band")
        }
    }

    func testTheScrollerAtTheEdgesReachesIntoTheBands() throws {
        guard UIApplication.shared.connectedScenes.first is UIWindowScene else { throw missing("scene", "the status bar and the safe area are a scene window's") }
        let (session, view) = try fixture()
        let safe = view.safeAreaInsets, list = try node(session, "list"), sv = try XCTUnwrap(list.scroll)
        XCTAssertEqual(list.reach, safe, "it reaches the band on each edge it meets, the sides' too (LLP 1123 D13)")
        XCTAssertEqual(sv.convert(sv.bounds, to: nil).minY, 0, accuracy: 0.5, "its scroll view starts at the screen's top")
        XCTAssertEqual(sv.convert(sv.bounds, to: nil).maxY, view.bounds.maxY, accuracy: 0.5, "and ends at its foot")
        XCTAssertEqual(sv.contentOffset.y + list.scrollTopInset(sv), 0, accuracy: 0.5, "scrollTop 0 is the rest under the band")
        let top = try node(session, "list-top")
        XCTAssertEqual(top.convert(top.bounds, to: nil).minY, safe.top, accuracy: 0.5, "its content shows where it did")
        // The CSS port is the laid-out box: the band is neither port nor content.
        XCTAssertEqual(sv.bounds.height - list.scrollPortInsets(sv).top - list.scrollPortInsets(sv).bottom, list.laidOutBox.height, accuracy: 0.5)
        // A scroller that clips its own overflow (`overflow-x: hidden`) keeps its reach, its clip given to its scroll view
        list.style["overflow_x"] = .string("hidden")
        list.syncScroll()
        XCTAssertEqual(list.reach, safe)
        XCTAssertFalse(list.clipsToBounds)
        // The agent still names it as what clips its content
        let facts = try XCTUnwrap(Agent(session: session).layout(["id": Int(top.id)])["node"] as? [String: Any])
        let clip = try XCTUnwrap(facts["clip"] as? [[String: Any]], "\(facts)")
        XCTAssertTrue(clip.contains { $0["id"] as? Int == Int(list.id) && $0["kind"] as? String == "overflow" }, "\(clip)")
    }

    func testATouchInABandReachesTheScrollerThere() throws {
        guard UIApplication.shared.connectedScenes.first is UIWindowScene else { throw missing("scene", "the status bar and the safe area are a scene window's") }
        let (session, view) = try fixture()
        let list = try node(session, "list"), sv = try XCTUnwrap(list.scroll), window = try XCTUnwrap(view.window)
        // A finger under the status bar or on the home indicator's band, as on a hand-built table view.
        for y in [view.safeAreaInsets.top / 2, view.bounds.maxY - view.safeAreaInsets.bottom / 2] {
            let hit = try XCTUnwrap(window.hitTest(CGPoint(x: view.bounds.midX + 60, y: y), with: nil), "nothing at y \(y)")
            XCTAssertTrue(hit.isDescendant(of: sv), "y \(y) reaches the scroller, not \(type(of: hit))")
        }
    }

    /// The page's edge list reaches through the session's margins, the bands D1 fits the page
    /// inside, to the window's edges, and holds its content inside the page's area by the margins it carries; a touch on
    /// a band reaches it (LLP 1123 D13, "The session's margins"). The first root leaves its ground to the session's
    /// canvas.
    func testAPagesEdgeListReachesThroughTheSessionsMargins() throws {
        guard UIApplication.shared.connectedScenes.first is UIWindowScene else { throw missing("scene", "the status bar and the safe area are a scene window's") }
        let (session, view) = try fixture()
        let p = session.presenter, margins = p.pageMargins
        guard margins != .zero else { throw XCTSkip("this screen's safe area leaves the page no margins: \(view.safeAreaInsets)") }
        let list = try node(session, "list"), window = try XCTUnwrap(view.window)
        until("the list's scroll view reaches the page's margins") { list.reach == margins }
        let sv = try XCTUnwrap(list.scroll)
        XCTAssertTrue(sv.writtenWhole, "the writer holds it")
        let area = p.viewport.convert(p.viewport.bounds.inset(by: margins), to: nil), page = list.convert(list.laidOutBox, to: nil)
        let reached = sv.convert(sv.bounds, to: nil)
        for (edge, margin, past) in [("top", margins.top, page.minY - reached.minY), ("right", margins.right, reached.maxX - page.maxX),
                                     ("bottom", margins.bottom, reached.maxY - page.maxY), ("left", margins.left, page.minX - reached.minX)] {
            let atEdge = edge == "top" ? abs(page.minY - area.minY) < 0.5 : edge == "bottom" ? abs(page.maxY - area.maxY) < 0.5
                : edge == "left" ? abs(page.minX - area.minX) < 0.5 : abs(page.maxX - area.maxX) < 0.5
            XCTAssertEqual(past, atEdge ? margin : 0, accuracy: 0.5, "\(edge): it reaches the margin past the page's area where it meets that edge")
        }
        // Its content starts and ends inside the page's area, at rest at scrollTop 0
        XCTAssertEqual(sv.contentOffset.y + sv.adjustedContentInset.top, 0, accuracy: 0.5)
        XCTAssertEqual(reached.minY + sv.adjustedContentInset.top, page.minY, accuracy: 0.5, "its content starts at the page's area")
        // A finger on each band the list reaches lands in it
        for point in [CGPoint(x: page.midX, y: reached.maxY - margins.bottom / 2), CGPoint(x: reached.maxX - margins.right / 2, y: page.midY)]
            where reached.contains(point) && !page.contains(point) {
            let hit = try XCTUnwrap(window.hitTest(point, with: nil), "nothing at \(point)")
            XCTAssertTrue(hit.isDescendant(of: sv), "\(point) reaches the list, not \(type(of: hit))")
        }
        // The session's canvas paints the first root's ground, and the root none of its own
        XCTAssertEqual((p.root.subviews.first as? NodeView)?.groundIsSessionCanvas, true)
    }

    /// A route's bars follow the scrollers the kernel registers on its top and bottom: the short
    /// list meeting the bar's band on the top and the long list meeting the bottom's on the bottom, and the long list on
    /// both once the route names it as its content scroller (LLP 1123, the insets model's rule 4).
    func testARoutesEdgesFollowTheScrollersItRegisters() throws {
        guard UIApplication.shared.connectedScenes.first is UIWindowScene else { throw missing("scene", "a route's bars are a scene window's") }
        let (session, _) = try fixture("OWNER_EDGE_SCROLLERS")
        let p = session.presenter, routeNode = try node(session, "route")
        let route = try XCTUnwrap(p.navigationHost.controllers[routeNode.id])
        let short = try XCTUnwrap(try node(session, "short").scrollView), long = try XCTUnwrap(try node(session, "list").scrollView)
        until("the route's edges follow the short list on the top and the long one on the bottom") {
            route.contentScrollView(for: .top) === short && route.contentScrollView(for: .bottom) === long
        }
        XCTAssertNotNil(p.owners.edgeScrollers[routeNode.id], "the kernel registers the route's edges")
        XCTAssertTrue(route.collapseScroll?.scrollView === short, "the title collapses with the short list")
        XCTAssertTrue(route.edgeScroll?.scrollView === long, "the bottom edge is the long list's")
        p.press(try node(session, "name").id)
        until("both edges follow the long list the route names") {
            route.contentScrollView(for: .top) === long && route.contentScrollView(for: .bottom) === long
        }
        XCTAssertTrue(route.collapseScroll?.scrollView === long, "the title collapses with the long list")
    }

    /// A scroller an app selects for a route's edge (`setContentScrollView`) is the route's registration there, which
    /// the edge pass lets go once the scroller leaves the window and takes back once it returns, as it does one the
    /// kernel registers.
    func testARouteLetsGoOfAScrollerAnAppSelectedWhileItIsOutOfTheWindow() throws {
        guard #available(iOS 26.0, *) else { throw XCTSkip("the edge pass follows a scroller's window from iOS 26") }
        guard UIApplication.shared.connectedScenes.first is UIWindowScene else { throw missing("scene", "a route's bars are a scene window's") }
        let (session, _) = try fixture("OWNER_EDGE_SCROLLERS")
        let p = session.presenter, routeNode = try node(session, "route")
        let route = try XCTUnwrap(p.navigationHost.controllers[routeNode.id])
        let short = try node(session, "short"), long = try node(session, "list")
        p.press(try node(session, "name").id)
        until("both edges follow the long list the route names") { route.collapseScroll === long && route.edgeScroll === long }
        route.setContentScrollView(try XCTUnwrap(short.scrollView), for: .bottom)
        XCTAssertTrue(p.navigationHost.runOwedScrollEdges(of: route), "the edge pass the selection owes")
        XCTAssertTrue(route.edgeScroll === short, "the app's selection is the bottom edge's registration")
        waitForMainQueue()
        XCTAssertFalse(route.scrollEdgesOwed)
        XCTAssertEqual((p.viewport as? Viewport)?.edgesOwed, false, "no edge pass waits to run")
        let parent = try XCTUnwrap(short.superview), index = try XCTUnwrap(parent.subviews.firstIndex(of: short))
        short.removeFromSuperview()
        XCTAssertEqual((p.viewport as? Viewport)?.edgesOwed, true, "leaving the window queued an edge pass")
        waitForMainQueue()
        XCTAssertNil(route.edgeScroll, "the bottom edge let the scroller go")
        parent.insertSubview(short, at: index)
        XCTAssertEqual((p.viewport as? Viewport)?.edgesOwed, true, "coming back queued an edge pass")
        waitForMainQueue()
        XCTAssertTrue(route.edgeScroll === short, "the bottom edge took the app's selection back")
    }

    /// The route's content root clears the bar's band, so a control bar above a large title's list
    /// is laid out below the bar and no ride moves it; the list's top lies below the band, so the route registers no
    /// scroller on its top edge for the title to collapse with (LLP 1123 D3, the insets model's rule 4).
    func testAControlBarUnderALargeTitleIsLaidOutBelowTheBar() throws {
        guard UIApplication.shared.connectedScenes.first is UIWindowScene else { throw missing("scene", "the title belongs to a scene window") }
        guard #available(iOS 26.0, *) else { throw XCTSkip("control bars require iOS 26") }
        let (session, _) = try fixture("CONTROL_BARS")
        let p = session.presenter
        p.press(try node(session, "pick-large").id)
        let filter = try node(session, "filter"), list = try node(session, "list")
        p.apply(wireBatch([["op": "props", "id": Int(filter.id), "set": ["accessibilityRole": "group"]]]))
        let route = try XCTUnwrap(p.navigationHost.activeRoute), bar = try XCTUnwrap(route.navigationController?.navigationBar)
        let gap = { filter.convert(filter.bounds, to: nil).minY - bar.convert(bar.bounds, to: nil).maxY }
        until("the filter is laid out 8 points below the large title's bar, its margin") {
            route.scoped == nil && !Agent(session: session).nativeInFlight() && route.edgeScroll === list && abs(gap() - 8) <= 0.5
        }
        XCTAssertEqual(route.navigationItem.largeTitleDisplayMode, .always)
        XCTAssertTrue(filter.transform.isIdentity, "no ride moves the control bar")
        XCTAssertNil(route.collapseScroll, "no scroller meets the bar's band")
    }

    /// What is fixed to the viewport is laid out in the page's area and drawn there, not from the bands' corner
    /// (LLP 1130 D1).
    func testAFixedBoxIsDrawnInThePagesArea() throws {
        guard UIApplication.shared.connectedScenes.first is UIWindowScene else { throw missing("scene", "the status bar and the safe area are a scene window's") }
        let (session, view) = try fixture("PAGE_EDGES_TALL")
        let p = session.presenter, m = p.pageMargins
        guard m != .zero else { throw XCTSkip("this screen's safe area leaves the page no margins: \(view.safeAreaInsets)") }
        let bar = try node(session, "bar"), window = try XCTUnwrap(view.window), drawn = bar.convert(bar.laidOutBox, to: nil)
        XCTAssertEqual(drawn.maxY, window.bounds.maxY - m.bottom, accuracy: 0.5, "the bar sits on the area's foot")
        XCTAssertEqual(drawn.minX, m.left, accuracy: 0.5)
        XCTAssertEqual(drawn.width, window.bounds.width - m.left - m.right, accuracy: 0.5)
    }

    /// On a page longer than its area, a list at the page's top reaches the margins it meets
    /// at the page's offset zero and keeps them, with its adjusted insets and offset, as the page scrolls; a fixed
    /// bar at the page's foot reaches the margins where it is drawn, though the document runs on past the foot
    /// (LLP 1123 D13, "The session's margins").
    func testAScrolledPageKeepsItsListsMarginsAndAFixedBarReachesItsOwn() throws {
        guard UIApplication.shared.connectedScenes.first is UIWindowScene else { throw missing("scene", "the status bar and the safe area are a scene window's") }
        let (session, view) = try fixture("PAGE_EDGES_TALL")
        let p = session.presenter, m = p.pageMargins
        guard m != .zero else { throw XCTSkip("this screen's safe area leaves the page no margins: \(view.safeAreaInsets)") }
        let list = try node(session, "list"), window = try XCTUnwrap(view.window)
        until("the list reaches the margins it meets") { list.reach == UIEdgeInsets(top: m.top, left: m.left, bottom: 0, right: m.right) }
        until("the bar reaches the margins it meets") { (try? node(session, "bar"))?.reach == UIEdgeInsets(top: 0, left: m.left, bottom: m.bottom, right: m.right) }
        let bar = try node(session, "bar"), sv = try XCTUnwrap(list.scroll)
        XCTAssertGreaterThan(p.viewport.contentSize.height, p.viewport.bounds.height, "the page scrolls")
        XCTAssertEqual(bar.convert(bar.laidOutBox, to: nil).maxY, window.bounds.maxY - m.bottom, accuracy: 0.5, "the bar is laid out at the area's foot")
        XCTAssertEqual(bar.convert(bar.bounds, to: nil).maxY, window.bounds.maxY, accuracy: 0.5, "and runs to the screen's foot")
        let insets = sv.adjustedContentInset, offset = sv.contentOffset, drawn = bar.convert(bar.bounds, to: nil)
        p.viewport.setContentOffset(CGPoint(x: 0, y: 200), animated: false)
        waitForMainQueue("the page's scroll handled")
        XCTAssertEqual(list.reach, UIEdgeInsets(top: m.top, left: m.left, bottom: 0, right: m.right), "judged at the page's offset zero")
        XCTAssertEqual(sv.adjustedContentInset, insets)
        XCTAssertEqual(sv.contentOffset, offset)
        XCTAssertEqual(bar.convert(bar.bounds, to: nil), drawn, "the page does not scroll the bar")
    }

    func testARouteWithNoBarRunsItsScrollerUnderTheStatusBar() throws {
        guard UIApplication.shared.connectedScenes.first is UIWindowScene else { throw missing("scene", "the status bar and the safe area are a scene window's") }
        let (session, view) = try fixture("BARLESS_ROUTE")
        guard view.safeAreaInsets.top > 0 else {
            throw XCTSkip("no status bar above the route for its scroller to run under: the iPhone Duo's stands in a side column")
        }
        let list = try node(session, "list"), route = try node(session, "route"), top = try node(session, "list-top")
        until("the route's scroller is UIKit's to inset") { list.scrollView?.adjustedContentInset.top ?? 0 > 0 }
        let sv = try XCTUnwrap(list.scrollView), safe = view.safeAreaInsets
        XCTAssertEqual(sv.convert(sv.bounds, to: nil).minY, 0, accuracy: 0.5, "its scroll view starts at the screen's top")
        XCTAssertEqual(route.convert(route.laidOutBox, to: nil).minY, safe.top, accuracy: 0.5, "its root lies in its content root (LLP 1123 D3)")
        XCTAssertEqual(top.convert(top.bounds, to: nil).minY, safe.top, accuracy: 0.5, "its content starts below the status bar")
        XCTAssertEqual(sv.contentOffset.y + list.scrollTopInset(sv), 0, accuracy: 0.5, "at scrollTop 0")
    }

    func testAGroupedListAtTheEdgesReachesIntoTheBands() throws {
        guard UIApplication.shared.connectedScenes.first is UIWindowScene else { throw missing("scene", "the status bar and the safe area are a scene window's") }
        ExactGroupedLists.install()
        let (session, view) = try fixture("PAGE_EDGES_GROUPED")
        let list = try node(session, "list"), safe = view.safeAreaInsets
        // The bands at the top and the foot, or the foot's and the sides' on the iPhone Duo, whose status bar stands in a side column
        until("UIKit draws the list") { list.scrollView is UICollectionView && list.reach.top + list.reach.bottom > 0 }
        let cv = try XCTUnwrap(list.scrollView as? UICollectionView)
        XCTAssertEqual(list.reach, safe, "it reaches the band on each edge it meets, the sides' too (LLP 1123 D13)")
        XCTAssertEqual(cv.convert(cv.bounds, to: nil).minY, 0, accuracy: 0.5, "its collection view starts at the screen's top")
        XCTAssertEqual(cv.convert(cv.bounds, to: nil).maxY, view.bounds.maxY, accuracy: 0.5, "and ends at its foot")
        XCTAssertEqual(cv.contentOffset.y + list.scrollTopInset(cv), 0, accuracy: 0.5, "scrollTop 0 is the rest under the band")
        cv.layoutIfNeeded()
        let first = try XCTUnwrap(cv.visibleCells.min { $0.frame.minY < $1.frame.minY })
        XCTAssertGreaterThanOrEqual(first.convert(first.bounds, to: nil).minY, safe.top - 0.5, "its first card starts below the status bar")
        if safe.top > 0 {
            let hit = try XCTUnwrap(view.window?.hitTest(CGPoint(x: view.bounds.midX, y: safe.top / 2), with: nil))
            XCTAssertTrue(hit.isDescendant(of: cv), "a finger under the status bar reaches the list, not \(type(of: hit))")
        }
    }

    /// The offset of a grouped list's collection view, which UIKit sets as
    /// it insets it, follows the same rule as a `ScrollView`'s: set inside an
    /// animation on a list no frame has shown, it is there at once.
    func testAGroupedListsOffsetInsideAnAnimationMovesOnlyIfItShowed() throws {
        guard UIApplication.shared.connectedScenes.first is UIWindowScene else { throw missing("scene", "the status bar and the safe area are a scene window's") }
        ExactGroupedLists.install()
        let (session, _) = try fixture("PAGE_EDGES_GROUPED")
        let list = try node(session, "list")
        until("UIKit draws the list") { list.scrollView is UICollectionView && list.reach.top + list.reach.bottom > 0 }
        let cv = try XCTUnwrap(list.scrollView as? UICollectionView)
        waitFor("a frame shows the list") { session.presenter.showed(list) }
        let rest = cv.contentOffset
        UIView.animate(withDuration: 0.5) { cv.contentOffset.y = rest.y + 20 }
        XCTAssertNotNil(cv.layer.animation(forKey: "bounds.origin") ?? cv.layer.animation(forKey: "bounds"), "a list that showed moves with the animation")
        cv.layer.removeAllAnimations()
        list.isHidden = true
        waitFor("a frame shows it hidden") { list.layer.presentation()?.isHidden == true }
        list.isHidden = false
        UIView.animate(withDuration: 0.5) { cv.contentOffset.y = rest.y }
        XCTAssertEqual(cv.layer.animationKeys() ?? [], [], "one shown again since the last frame is at its offset at once")
    }

    /// A transcript in a box over a composer its author filled: the composer is no bar, so
    /// the rows stop above it, and the top still runs under the inline bar, as a hand-built
    /// table under its navigation bar does whatever is pinned under it (bake-off r28's chat).
    func testAListOverAFilledComposerStillRunsUnderTheBar() throws {
        guard UIApplication.shared.connectedScenes.first is UIWindowScene else { throw missing("scene", "the bars and the safe area are a scene window's") }
        guard #available(iOS 26.0, *) else { throw XCTSkip("control bars are iOS 26's, where UIKit draws the edge effect over them") }
        let (session, _) = try fixture("CONTROL_BARS")
        session.presenter.press(try node(session, "pick-filled").id)
        until("the transcript runs under the bar") {
            guard let sv = (try? self.node(session, "wrapped"))?.scrollView else { return false }
            return abs(sv.convert(sv.bounds, to: nil).minY) < 0.5
        }
        let list = try node(session, "wrapped"), sv = try XCTUnwrap(list.scrollView), composer = try node(session, "filled-composer")
        XCTAssertEqual(list.reach.bottom, 0, "the filled composer keeps the rows above it")
        XCTAssertEqual(sv.convert(sv.bounds, to: nil).minY, 0, accuracy: 0.5, "its scroll view runs up under the bar")
        XCTAssertEqual(sv.convert(sv.bounds, to: nil).maxY, composer.convert(composer.bounds, to: nil).minY, accuracy: 0.5, "and stops at the composer")
        let route = try XCTUnwrap(session.presenter.navigationHost.activeRoute)
        XCTAssertTrue(route.contentScrollView(for: .top) === sv, "the bar's edge effect follows it")
    }

    /// A virtualized transcript over its composer (the chat recipe), shown when its messages
    /// arrive mid-push, opens with its newest row above the composer once the push lands, its
    /// scroll view reaching under the bar (LLP 1123 D13): the port the bar's band changes as
    /// the push lands keeps the reader at the end.
    func testAPushedTranscriptOpensWithItsNewestRowAboveItsComposer() throws {
        guard UIApplication.shared.connectedScenes.first is UIWindowScene else { throw missing("scene", "the bars and the safe area are a scene window's") }
        guard #available(iOS 26.0, *) else { throw XCTSkip("control bars are iOS 26's, where UIKit draws the edge effect over them") }
        let (session, _) = try fixture("CONTROL_BARS")
        session.presenter.press(try node(session, "pick-thread").id)
        until("the push lands, the transcript reaching under the bar") {
            // Not `node`: its XCTUnwrap records a failure while the messages are on their way.
            guard let list = session.presenter.views.values.first(where: { $0.props["testId"] == "transcript" }), list.window != nil else { return false }
            return list.reach.top > 0 && !Agent(session: session).nativeInFlight()
        }
        RunLoop.main.run(until: Date().addingTimeInterval(0.5))
        let composer = try node(session, "thread-composer"), last = try node(session, "message-30")
        XCTAssertEqual(last.convert(last.bounds, to: nil).maxY, composer.convert(composer.bounds, to: nil).minY - 6, accuracy: 1,
                       "the newest message ends at the composer's margin")
    }

    func testScrollTopIsKeptWhenTheBandGoes() throws {
        guard UIApplication.shared.connectedScenes.first is UIWindowScene else { throw missing("scene", "the status bar and the safe area are a scene window's") }
        let (session, view) = try fixture()
        guard view.safeAreaInsets.top > 0 else {
            throw XCTSkip("no status bar above the page for its band to leave: the iPhone Duo's stands in a side column")
        }
        let p = session.presenter, list = try node(session, "list"), sv = try XCTUnwrap(list.scroll)
        sv.contentOffset.y = 100 - list.scrollTopInset(sv)
        p.press(try node(session, "head").id)
        until("a line above the scroller takes it off the top edge") { list.reach.top == 0 && (try? node(session, "header")) != nil }
        XCTAssertGreaterThan(list.reach.bottom, 0, "it keeps the bottom band")
        XCTAssertEqual(sv.contentOffset.y + list.scrollTopInset(sv), 100, accuracy: 0.5, "the logical scrollTop is kept")
        p.press(try node(session, "head").id)
        until("the band comes back") { list.reach.top > 0 }
        XCTAssertEqual(sv.contentOffset.y + list.scrollTopInset(sv), 100, accuracy: 0.5, "and kept again")
    }

    func testAScrollerThatFitsDoesNotScrollByItsBands() throws {
        guard UIApplication.shared.connectedScenes.first is UIWindowScene else { throw missing("scene", "the status bar and the safe area are a scene window's") }
        let (session, _) = try fixture()
        let p = session.presenter, list = try node(session, "list"), sv = try XCTUnwrap(list.scroll)
        p.press(try node(session, "shorten").id)
        until("the content is short") { (try? node(session, "filler"))?.bounds.height == 40 }
        let i = sv.adjustedContentInset
        XCTAssertLessThanOrEqual(sv.contentSize.height + i.top + i.bottom, sv.bounds.height + 0.5, "no range from the bands, as a table that fits")
    }
    /// #223: under `viewport-fit="cover"` a tab's route lays out in its content root, clear of the status bar, the tab
    /// bar and the home indicator (LLP 1123 D3), and its last scroller, with nothing under it, reaches the band on each
    /// edge it meets and takes it as its content inset, as a hand-built table runs under its tab bar (D13, D14): its end
    /// rests where its box ends and the bar's edge effect follows it. A route that pads its foot by `env()` holds the
    /// scroller clear of the band, as does a caption under it; content that fits gains no scroll range; a virtualized
    /// list reaches too.
    func testUnderACoverRootARoutesLastScrollerRunsUnderTheTabBar() throws {
        guard UIApplication.shared.connectedScenes.first is UIWindowScene else { throw missing("scene", "the tab bar and the safe area are a scene window's") }
        guard #available(iOS 26.0, *) else { throw XCTSkip("control bars are iOS 26's, where UIKit draws the edge effect over them") }
        let (session, _) = try fixture("COVER_TABS")
        let p = session.presenter, routeNode = try node(session, "route-home")
        let route = try XCTUnwrap(p.navigationHost.controllers[routeNode.id])
        let foot = { route.view.convert(route.view.bounds, to: nil).maxY }
        // Not `node`: its XCTUnwrap records a failure while a variant is on its way.
        let list = { p.views.values.first { $0.props["testId"] == "list" && $0.window != nil } }
        until("the scroller runs under the tab bar") { (list()?.reach.bottom ?? 0) > 0.5 }
        let band = route.view.safeAreaInsets
        XCTAssertGreaterThan(band.bottom, 0.5)
        var v = try XCTUnwrap(list()), sv = try XCTUnwrap(v.scrollView)
        let box = v.convert(v.laidOutBox, to: nil)
        XCTAssertEqual(box.maxY, foot() - band.bottom, accuracy: 0.5, "laid out in the content root, above the band")
        XCTAssertEqual(v.reach, band, "it reaches the band on each edge it meets, under the status bar too, as a tab's table runs")
        XCTAssertEqual(sv.convert(sv.bounds, to: nil).maxY, foot(), accuracy: 0.5, "its scroll view reaches the route's foot, under the bar")
        XCTAssertEqual(sv.adjustedContentInset.bottom, band.bottom, accuracy: 0.5, "inset by the band alone")
        XCTAssertTrue(route.contentScrollView(for: .bottom) === sv, "the tab bar's edge effect follows it")
        sv.contentOffset.y = sv.contentSize.height + sv.adjustedContentInset.bottom - sv.bounds.height
        let end = try node(session, "end")
        XCTAssertEqual(end.convert(end.bounds, to: nil).maxY, box.maxY, accuracy: 0.5, "at its end the content rests where the box ends, above the bar")

        p.press(try node(session, "use-padded").id)
        until("the route pads its bottom by env()") { ((routeNode.kernelPadding?[2] ?? nil) ?? 0) > 0.5 && list() != nil }
        until("the padding holds the scroller clear of the band") { list()?.reach.bottom == 0 }
        v = try XCTUnwrap(list()); sv = try XCTUnwrap(v.scrollView)
        let padding = try XCTUnwrap(routeNode.kernelPadding?[2] ?? nil)
        XCTAssertEqual(v.convert(v.bounds, to: nil).maxY, foot() - band.bottom - padding, accuracy: 0.5, "the padding adds to the content root's clearance")
        XCTAssertEqual(sv.adjustedContentInset.bottom, 0, accuracy: 0.5, "and the scroller takes no inset")

        p.press(try node(session, "use-footer").id)
        until("a caption under the scroller keeps it above the bar") { list()?.reach.bottom == 0 && list()?.scrollView != nil }
        XCTAssertEqual(list()?.reach, UIEdgeInsets(top: band.top, left: band.left, bottom: 0, right: band.right))

        p.press(try node(session, "use-short").id)
        until("content that fits reaches the band") { (list()?.reach.bottom ?? 0) > 0.5 }
        v = try XCTUnwrap(list()); sv = try XCTUnwrap(v.scrollView)
        let i = sv.adjustedContentInset
        XCTAssertLessThanOrEqual(sv.contentSize.height + i.top + i.bottom, sv.bounds.height + 0.5, "and gains no scroll range")

        p.press(try node(session, "use-list").id)
        until("a virtualized list reaches the band") {
            guard let l = list(), l.scrollView != nil, p.listHost.entries[l.id] != nil else { return false }
            return abs(l.reach.bottom - band.bottom) < 0.5
        }
    }

    /// Under a large title too, a route's scroller below a line reaches the band at its foot and takes it as its inset,
    /// while its top and the title keep their places, as a hand-built table pinned from a fixed header to its view's
    /// bottom runs under its tab bar under a still title (#223, LLP 1123 D13, D14).
    func testUnderACoverRootAScrollerBelowALargeTitleRunsUnderTheTabBar() throws {
        guard UIApplication.shared.connectedScenes.first is UIWindowScene else { throw missing("scene", "the tab bar and the safe area are a scene window's") }
        let (session, _) = try fixture("COVER_TABS")
        let p = session.presenter, routeNode = try node(session, "route-home")
        let route = try XCTUnwrap(p.navigationHost.controllers[routeNode.id])
        let shown = { (id: String) in p.views.values.first { $0.props["testId"] == id && $0.window != nil } }
        p.press(try node(session, "use-titled").id)
        until("the route shows its large title over the lead") {
            route.navigationItem.largeTitleDisplayMode == .always && route.navigationController?.isNavigationBarHidden == false
                && shown("lead") != nil
        }
        until("the scroller's foot runs under the tab bar") { (shown("list")?.reach.bottom ?? 0) > 0.5 }
        let band = route.view.safeAreaInsets
        let v = try XCTUnwrap(shown("list")), sv = try XCTUnwrap(v.scrollView), lead = try XCTUnwrap(shown("lead"))
        let bar = try XCTUnwrap(route.navigationController?.navigationBar), foot = route.view.convert(route.view.bounds, to: nil).maxY
        XCTAssertFalse(route.collapseScroll === v, "the scroller is not the title's")
        XCTAssertEqual(v.convert(v.laidOutBox, to: nil).maxY, foot - band.bottom, accuracy: 0.5, "laid out in the content root, above the band")
        XCTAssertEqual(v.reach.bottom, band.bottom, accuracy: 0.5, "its foot reaches the band")
        XCTAssertEqual(v.reach.top, 0, accuracy: 0.5, "its top keeps its place")
        XCTAssertEqual(sv.convert(sv.bounds, to: nil).maxY, foot, accuracy: 0.5, "its scroll view reaches the route's foot, under the bar")
        XCTAssertEqual(sv.adjustedContentInset.bottom, band.bottom, accuracy: 0.5, "inset by the band alone")
        XCTAssertTrue(sv.automaticallyAdjustsScrollIndicatorInsets, "UIKit places the indicator at its tab bar")
        XCTAssertEqual(sv.verticalScrollIndicatorInsets, .zero)
        XCTAssertTrue(route.contentScrollView(for: .bottom) === sv, "the tab bar's edge effect follows it")
        let barHeight = bar.bounds.height, leadFrame = lead.convert(lead.bounds, to: nil)
        sv.setContentOffset(CGPoint(x: 0, y: sv.contentOffset.y + 300), animated: false)
        RunLoop.main.run(until: Date().addingTimeInterval(0.5))
        XCTAssertEqual(bar.bounds.height, barHeight, accuracy: 0.5, "the title stays large, as it does over a hand-built table below a header")
        XCTAssertEqual(lead.convert(lead.bounds, to: nil), leadFrame, "the line over the scroller stays")
    }

    /// With the tab bar hidden, a route's own 12 points of padding under its scroller hold the scroller clear of the
    /// home indicator's band, which the content root already clears: the scroller reaches none of it and takes no inset,
    /// as a table pinned 12 points above its safe area does (LLP 1123 D3, D13).
    func testWithTheTabBarHiddenARoutesOwnPaddingHoldsItsScrollerClearOfTheBand() throws {
        guard UIApplication.shared.connectedScenes.first is UIWindowScene else { throw missing("scene", "the tab bar and the safe area are a scene window's") }
        try paddedRoute("titled-padded", endingAbove: 0)
    }

    /// A route its own placement ends 12 points above the foot still ends at the home indicator's band, the deeper of the
    /// two (LLP 1123 D3, "A root its own placement sets in"), and holds its scroller clear of the band the same way.
    func testWithTheTabBarHiddenAShortRoutesScrollerTakesNoBottomInset() throws {
        guard UIApplication.shared.connectedScenes.first is UIWindowScene else { throw missing("scene", "the tab bar and the safe area are a scene window's") }
        try paddedRoute("titled-padded-short", endingAbove: 12)
    }

    /// One its placement ends 48 points above the foot, past the band, ends there, its scroller clear of the band too.
    func testWithTheTabBarHiddenARouteClearOfTheSafeAreaTakesNoBottomInset() throws {
        guard UIApplication.shared.connectedScenes.first is UIWindowScene else { throw missing("scene", "the tab bar and the safe area are a scene window's") }
        try paddedRoute("titled-padded-clear", endingAbove: 48)
    }

    private func paddedRoute(_ shape: String, endingAbove gap: CGFloat) throws {
        guard #available(iOS 18.0, *) else { throw XCTSkip("hiding the tab bar is iOS 18's") }
        let (session, _) = try fixture("COVER_TABS")
        let p = session.presenter, routeNode = try node(session, "route-home")
        let route = try XCTUnwrap(p.navigationHost.controllers[routeNode.id]), tabs = try XCTUnwrap(route.tabBarController)
        let shown = { (id: String) in p.views.values.first { $0.props["testId"] == id && $0.window != nil } }
        p.press(try node(session, "use-\(shape)").id)
        until("the shape is laid out") { shown("lead") != nil && shown("list")?.scrollView != nil && !Agent(session: session).nativeInFlight() }
        tabs.setTabBarHidden(true, animated: false)
        let foot = { route.view.convert(route.view.bounds, to: nil).maxY }
        let window = try XCTUnwrap(route.view.window)
        waitFor("the bar is hidden and the route ends at the deeper of its placement, \(gap) points, and the band", cap: 5, facts: {
            "route \(routeNode.convert(routeNode.bounds, to: nil)), its controller's view \(route.view.convert(route.view.bounds, to: nil)), band \(route.view.safeAreaInsets), window \(window.bounds)"
        }) {
            tabs.isTabBarHidden && !Agent(session: session).nativeInFlight()
                && abs(routeNode.convert(routeNode.bounds, to: nil).maxY - (foot() - max(gap, route.view.safeAreaInsets.bottom))) < 0.5
        }
        RunLoop.main.run(until: Date().addingTimeInterval(0.3))
        let v = try XCTUnwrap(shown("list")), sv = try XCTUnwrap(v.scrollView), box = v.convert(v.bounds, to: nil)
        XCTAssertEqual(box.maxY, routeNode.convert(routeNode.bounds, to: nil).maxY - 12, accuracy: 0.5, "the list ends at the route's padding")
        XCTAssertEqual(v.reach.bottom, 0, accuracy: 0.5, "held clear of the band, it reaches none of it")
        XCTAssertEqual(sv.convert(sv.bounds, to: nil).maxY, box.maxY, accuracy: 0.5)
        XCTAssertEqual(sv.adjustedContentInset.bottom, 0, accuracy: 0.5, "and takes no inset")
    }

    /// With the tabs shown away from the route's foot (an iPad's, at the top), a route's own padding under its scroller
    /// holds it clear of the home indicator's band as with the bar hidden (LLP 1123 D13).
    func testWithTheTabsAwayFromTheFootARoutesOwnPaddingHoldsItsScrollerClearOfTheBand() throws {
        guard UIApplication.shared.connectedScenes.first is UIWindowScene else { throw missing("scene", "the tab bar and the safe area are a scene window's") }
        let (session, _) = try fixture("COVER_TABS")
        let p = session.presenter, routeNode = try node(session, "route-home")
        let route = try XCTUnwrap(p.navigationHost.controllers[routeNode.id])
        let shown = { (id: String) in p.views.values.first { $0.props["testId"] == id && $0.window != nil } }
        p.press(try node(session, "use-titled-padded").id)
        until("the shape is laid out") { shown("list") != nil && !Agent(session: session).nativeInFlight() }
        // Where the tab bar stands is read once it has settled, not at boot
        let tabsAway = route.tabBarController.map { tabs in
            let bar = RouteGeometry.shownBar(tabs.tabBar)
            return bar == nil || bar!.convert(bar!.bounds, to: nil).midY < tabs.view.bounds.midY
        } ?? true
        guard tabsAway, route.tabBarController.map({ tabs in
            if #available(iOS 18.0, *) { return !tabs.isTabBarHidden } else { return true }
        }) == true else { throw XCTSkip("the tabs are at the route's foot here; an iPad shows them at the top") }
        RunLoop.main.run(until: Date().addingTimeInterval(0.3))
        let v = try XCTUnwrap(shown("list")), sv = try XCTUnwrap(v.scrollView)
        XCTAssertEqual(v.reach.bottom, 0, accuracy: 0.5, "held clear of the band, it reaches none of it")
        XCTAssertEqual(sv.adjustedContentInset.bottom, 0, accuracy: 0.5, "and takes no inset")
    }

    /// Under a cover root with no tab bar, a pushed route with no bar that ignores its top gives its bottom edge to its
    /// scroller, which reaches the home indicator's band and takes it as its bottom inset. The route's content root
    /// extends under the status bar, and the scroller, which does not ignore its top, takes that band as its top inset,
    /// as a table pinned to its controller view's top does (LLP 1123 D4's scrollers, D14).
    func testACoverRouteThatIgnoresItsTopGivesItsScrollerTheBottomEdge() throws {
        guard UIApplication.shared.connectedScenes.first is UIWindowScene else { throw missing("scene", "the safe area is a scene window's") }
        let (session, _) = try fixture("COVER_BARLESS_TOP")
        let p = session.presenter
        p.press(try node(session, "open").id)
        until("the page is pushed") { p.views.values.contains { $0.props["testId"] == "route-page" && $0.window != nil } && !Agent(session: session).nativeInFlight() }
        let routeNode = try node(session, "route-page"), list = try node(session, "page-list")
        let route = try XCTUnwrap(p.navigationHost.controllers[routeNode.id]), sv = try XCTUnwrap(list.scrollView)
        let band = route.view.safeAreaInsets
        until("the scroller takes the bottom edge") { route.edgeScroll === list && abs(sv.adjustedContentInset.bottom - band.bottom) < 0.5 }
        XCTAssertEqual(routeNode.convert(routeNode.bounds, to: nil).minY, 0, accuracy: 0.5, "the route extends under the status bar")
        XCTAssertEqual(sv.adjustedContentInset.top, band.top, accuracy: 0.5, "its scroller's inset takes the top band")
        XCTAssertEqual(sv.convert(sv.bounds, to: nil).maxY, route.view.convert(route.view.bounds, to: nil).maxY, accuracy: 0.5,
                       "it reaches the route's foot")
    }

    /// A cover route's bottom-only scroller, under a button, holds the route's bottom edge and stays at its start as the
    /// route's bar turns transparent and back.
    func testABottomOnlyScrollerStaysAtItsStartAsItsRoutesBarTurnsTransparent() throws {
        guard UIApplication.shared.connectedScenes.first is UIWindowScene else { throw missing("scene", "the safe area is a scene window's") }
        let (session, _) = try fixture("COVER_BARLESS_TOP")
        let p = session.presenter, agent = Agent(session: session)
        p.press(try node(session, "open-lead").id)
        until("lead is pushed") { p.views.values.contains { $0.props["testId"] == "route-lead" && $0.window != nil } && !agent.nativeInFlight() }
        let routeNode = try node(session, "route-lead"), list = try node(session, "lead-list")
        let route = try XCTUnwrap(p.navigationHost.controllers[routeNode.id]), sv = try XCTUnwrap(list.scrollView)
        until("the list holds the bottom edge alone") { route.edgeScroll === list && route.collapseScroll !== list }
        for transparent in [true, false] {
            p.press(try node(session, "clear").id)
            until("the bar's transparency is \(transparent)") {
                RouteGeometry.transparentBar(routeNode) == transparent && route.edgeScroll === list && !agent.nativeInFlight()
            }
            XCTAssertEqual(sv.contentOffset.y + sv.adjustedContentInset.top, 0, accuracy: 0.5, "it stays at its start")
        }
    }

}
#endif
