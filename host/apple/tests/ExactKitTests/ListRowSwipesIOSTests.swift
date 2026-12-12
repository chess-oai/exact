#if os(iOS)
import UIKit
import XCTest
@testable import ExactKit
@testable import ExactNavigation
@testable import ExactCollections

/// A fill whose rows hold sideways swipe rows or menus is still a row fill: a swipe row whose
/// `overflow-y` is `hidden` or `clip` is a row's body, which no page pass reads, and a row's menu is the
/// menu pass's alone.
extension ListRowsIOSTests {
    /// Swipe row `id` in list 1 at `y`: a 300-wide row scrolling the strip `id + 1` that holds its body `id + 2` and its
    /// Delete button `id + 3`, 90 wide past the row's right edge, or `rightToLeft` wide past its left edge.
    private func swipeRow(_ id: Int, y: Double, props: [String: String] = ["swipeContent": "body", "swipeTrailing": "delete"],
                          overflowY: String? = "hidden", handlers: [String] = [], rightToLeft: Double? = nil) -> [[String: Any]] {
        var style: [String: Any] = ["overflow_x": "scroll"]
        if let overflowY { style["overflow_y"] = overflowY }
        if rightToLeft != nil { style["direction"] = "rtl" }
        return [
            ["op": "create", "id": id, "kind": "scroll", "props": props, "style": style, "handlers": handlers],
            ["op": "create", "id": id + 1, "kind": "view"],
            ["op": "create", "id": id + 2, "kind": "view", "props": ["id": "body"]],
            ["op": "create", "id": id + 3, "kind": "button", "props": ["id": "delete", "accessibilityLabel": "Delete"], "handlers": ["press"]],
            ["op": "children", "id": id + 1, "ids": [id + 2, id + 3]], ["op": "children", "id": id, "ids": [id + 1]],
            ["op": "frame", "id": id, "x": 0, "y": y, "w": 300, "h": 40],
        ] + (rightToLeft.map { rightToLeftStrip(of: id, delete: $0) } ?? [
            ["op": "frame", "id": id + 1, "x": 0, "y": 0, "w": 390, "h": 40],
            ["op": "frame", "id": id + 2, "x": 0, "y": 0, "w": 300, "h": 40], ["op": "frame", "id": id + 3, "x": 300, "y": 0, "w": 90, "h": 40],
            ["op": "content", "id": id, "w": 390, "h": 40],
        ])
    }

    private func retire(_ id: Int, leaving rows: [Int]) -> [[String: Any]] {
        [["op": "children", "id": 1, "ids": rows]] + (id...id + 3).map { ["op": "destroy", "id": $0] }
    }

    /// The fixture laid out, with list 1 the status bar's scroller.
    private func laidOutPresenter() throws -> Presenter {
        let p = presenter()
        p.viewport.frame = CGRect(x: 0, y: 0, width: 300, height: 300)
        p.apply(wireBatch([["op": "frame", "id": 30, "x": 0, "y": 0, "w": 300, "h": 300]]))
        XCTAssertTrue(p.navigationHost.scrollsToTopSelection === p.views[1]?.scroll)
        return p
    }

    /// Applies `ops` and says whether they ran as a row fill: the page passes turn `scrollsToTop` off on
    /// every scroller but the status bar's, list 5's among them.
    private func appliedAsRowFill(_ p: Presenter, _ ops: [[String: Any]]) throws -> Bool {
        let other = try XCTUnwrap(p.views[5]?.scroll)
        other.scrollsToTop = true
        p.apply(wireBatch(ops))
        return other.scrollsToTop
    }

    private func isRowFill(_ p: Presenter, _ ops: [[String: Any]]) -> Bool {
        let batch = wireBatch(ops)
        XCTAssertTrue(p.onlyListRows(batch), "every op is in list 1's rows")
        return p.onlyRowFill(batch)
    }

    func testAFillOfSidewaysSwipeRowsIsARowFill() throws {
        let p = try laidOutPresenter()
        defer { p.reset() }
        let built = swipeRow(200, y: 40) + swipeRow(220, y: 80) + [["op": "children", "id": 1, "ids": [10, 200, 220]]]
        XCTAssertTrue(isRowFill(p, built))
        XCTAssertTrue(try appliedAsRowFill(p, built), "a fill that builds swipe rows")
        let row = try XCTUnwrap(p.views[200])
        XCTAssertTrue(row.sidewaysSwipeRow)
        XCTAssertNil(row.scroll, "the swipe host took the row: it waits for a touch to make its scroll view")

        // A touch gives row 200 its scroll view, which owes no page pass: the status bar never takes it
        row.needScroll()
        XCTAssertTrue(p.scrollers.contains(200))
        XCTAssertEqual(row.scrollView?.scrollsToTop, false, "it leaves the status bar's tap to list 1")
        let plain: [[String: Any]] = [
            ["op": "create", "id": 240, "kind": "view"], ["op": "children", "id": 1, "ids": [10, 200, 220, 240]],
            ["op": "frame", "id": 240, "x": 0, "y": 120, "w": 300, "h": 40],
        ]
        XCTAssertTrue(isRowFill(p, plain), "a swipe row's scroll view is no scroller in the rows")
        XCTAssertTrue(try appliedAsRowFill(p, plain))
        let body: [[String: Any]] = [["op": "props", "id": 202, "set": ["accessibilityLabel": "Lunch"]]]
        XCTAssertTrue(isRowFill(p, body), "an op inside a swipe row the batch leaves is its list's rows")
        XCTAssertTrue(try appliedAsRowFill(p, body))

        let dormant = retire(220, leaving: [10, 200, 240])
        XCTAssertTrue(isRowFill(p, dormant), "the ops in a swipe row with no scroll view are its list's rows")
        XCTAssertTrue(try appliedAsRowFill(p, dormant))
        let live = retire(200, leaving: [10, 240])
        XCTAssertTrue(isRowFill(p, live), "the ops in a swipe row with its scroll view are its list's rows")
        XCTAssertTrue(try appliedAsRowFill(p, live))
        XCTAssertFalse(p.scrollers.contains(200))

        XCTAssertTrue(isRowFill(p, swipeRow(300, y: 40, overflowY: "clip") + [["op": "children", "id": 1, "ids": [10, 240, 300]]]))
        for (what, ops) in [
            ("a sideways scroller with no swipe actions", swipeRow(300, y: 40, props: [:])),
            ("a swipe row that scrolls vertically", swipeRow(300, y: 40, overflowY: "auto")),
            ("a swipe row whose vertical overflow is unsaid", swipeRow(300, y: 40, overflowY: nil)),
        ] {
            XCTAssertFalse(isRowFill(p, ops + [["op": "children", "id": 1, "ids": [10, 240, 300]]]), what)
        }
    }

    /// A food diary's fills as layout makes them (`swipe-rows-route.contract`): each row is a swipe row whose body has a
    /// context menu, in the list a route names as its scroller. Each batch that builds rows as the list travels is a row
    /// fill, with the terms the kernel sends each swipe row it builds (`scrollTerms`).
    func testADiarysFillsAreRowFills() throws {
        let session = ExactApp.shared.makeSession(label: "swipe-rows-fill")
        session.clock = 0
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 700))
        let host = UIViewController(), view = ExactView(session: session)
        window.rootViewController = host
        window.makeKeyAndVisible()
        host.view.addSubview(view)
        view.frame = window.bounds
        defer { session.destroy(); window.isHidden = true }
        XCTAssertNil(session.boot(plan: try fixturePlan("SWIPE_ROWS_ROUTE"), size: window.bounds.size).error)
        view.layoutIfNeeded()
        let p = session.presenter
        p.listHost.settle()
        session.drainFill()
        let list = try XCTUnwrap(p.views.values.first { $0.props["testId"] == "food-rows" })
        let scroll = try XCTUnwrap(list.scroll)
        var fills = 0, terms = 0, refused: [String] = []
        session.onApplyForTests = { batch in
            guard batch.ops.contains(where: { $0.op == .create && $0.kind == "scroll" }) else { return }
            fills += 1
            terms += batch.ops.filter { $0.op == .unknown && $0.payload["op"] as? String == "scrollTerms" }.count
            // What `Presenter.apply` asks first
            if !(p.onlyListRows(batch) && p.onlyRowFill(batch)) { refused.append(Set(batch.ops.map { "\($0.op)" }).sorted().joined(separator: " ")) }
        }
        for y in stride(from: 600, through: 6000, by: 600) {
            scroll.contentOffset.y = CGFloat(y)
            p.listHost.settle()
            session.drainFill()
        }
        session.onApplyForTests = nil
        XCTAssertGreaterThan(fills, 5, "the scroll built the rows it passed")
        XCTAssertGreaterThan(terms, 0, "the kernel sent the swipe rows their terms")
        XCTAssertEqual(refused, [], "these fills ran the page passes")
        let rows = p.views.values.filter(\.sidewaysSwipeRow)
        XCTAssertFalse(rows.isEmpty)
        XCTAssertTrue(rows.allSatisfy { $0.extras?.scrollTerms != nil }, "each swipe row holds the terms its fill sent")
    }

    /// A fill that moves a swipe row's content origin keeps the place a reader scrolled it to, as CSS keeps `scrollLeft`
    /// through a layout: a fill takes no place of its own (`captureScrollPosition`), and an earlier batch's is not the
    /// reader's now. Only content flowed from its end has an origin to move: the kernel places a strip past a row's left
    /// edge only on a reversed axis, which then ends at the row's right edge (`content_extent`).
    func testAFillKeepsASwipeRowsSidewaysPlaceAcrossItsOrigin() throws {
        let p = try laidOutPresenter()
        defer { p.reset() }
        // Right to left, row 200's body fills it and its 90-point Delete action lies past its left edge
        p.apply(wireBatch(swipeRow(200, y: 40, rightToLeft: 90) + [["op": "children", "id": 1, "ids": [10, 200]]]))
        let row = try XCTUnwrap(p.views[200])
        row.needScroll()
        // A batch outside the rows (tab 70's face) takes every scroller's place, row 200's at its start
        p.apply(wireBatch([["op": "props", "id": 71, "set": ["accessibilityLabel": "Diary"]]]))
        let sv = try XCTUnwrap(row.scrollView)
        XCTAssertEqual(sv.contentOffset.x, 90, "it opens at its start, the body in view")
        XCTAssertEqual(sv.contentOffset.x + row.scrollLeftInset(sv), 0)
        sv.contentOffset.x = 50
        // Its Delete action grows to 110 points
        let grown = rightToLeftStrip(of: 200, delete: 110)
        XCTAssertTrue(isRowFill(p, grown))
        p.apply(wireBatch(grown))
        XCTAssertEqual(sv.contentOffset.x, 70, "the reader's place moves with the strip's origin")
        XCTAssertEqual(sv.contentOffset.x + row.scrollLeftInset(sv), -40, "scrollLeft stays where the reader put it")
    }

    /// Swipe row `id`'s strip as a right-to-left row lays it out: its 300-point body at the row's right edge and its
    /// Delete action, `delete` wide, past the row's left edge, where the strip's content starts.
    private func rightToLeftStrip(of id: Int, delete: Double) -> [[String: Any]] {
        [["op": "frame", "id": id + 1, "x": -delete, "y": 0, "w": 300 + delete, "h": 40],
         ["op": "frame", "id": id + 2, "x": delete, "y": 0, "w": 300, "h": 40],
         ["op": "frame", "id": id + 3, "x": 0, "y": 0, "w": delete, "h": 40],
         ["op": "content", "id": id, "x": -delete, "y": 0, "w": 300 + delete, "h": 40]]
    }

    /// A swipe row with a `scroll` listener has its scroll view from the start, and a fill builds it as it does any other
    /// swipe row: the status bar never takes it, so its scroll view starts with `scrollsToTop` off.
    func testAFillOfSwipeRowsWithScrollListenersIsARowFill() throws {
        let p = try laidOutPresenter()
        defer { p.reset() }
        let built = swipeRow(200, y: 40, handlers: ["scroll"]) + [["op": "children", "id": 1, "ids": [10, 200]]]
        XCTAssertTrue(isRowFill(p, built))
        XCTAssertTrue(try appliedAsRowFill(p, built))
        let sv = try XCTUnwrap(p.views[200]?.scrollView, "the listener made its scroll view")
        XCTAssertFalse(sv.scrollsToTop, "it leaves the status bar's tap to list 1")
    }

    /// A batch that makes a swipe row follow its end is no row fill, so it restores scroll positions and the row comes
    /// to rest at its end.
    func testASwipeRowThatComesToFollowItsEndRestsThere() throws {
        let p = try laidOutPresenter()
        defer { p.reset() }
        // Row 200's strip is 80 tall in its 40-point row
        p.apply(wireBatch(swipeRow(200, y: 40) + [
            ["op": "children", "id": 1, "ids": [10, 200]], ["op": "frame", "id": 201, "x": 0, "y": 0, "w": 390, "h": 80],
            ["op": "content", "id": 200, "w": 390, "h": 80],
        ]))
        let row = try XCTUnwrap(p.views[200])
        row.needScroll()
        p.apply(wireBatch([])) // what the touch owes is paid, so the props op alone decides the fill
        let sv = try XCTUnwrap(row.scrollView)
        let follow: [[String: Any]] = [["op": "props", "id": 200, "set": ["scrollFollowEnd": "true"]]]
        XCTAssertFalse(isRowFill(p, follow))
        p.apply(wireBatch(follow))
        XCTAssertEqual(sv.contentOffset.y, 40, "it rests at its end")
    }

    /// A fill that moves a swipe row by its frame alone is a row fill, after a menu pass, which keeps the rows' cache
    /// and drops only what it read for menus.
    func testAFillThatMovesASwipeRowIsARowFill() throws {
        let p = try laidOutPresenter()
        defer { p.reset() }
        let built = swipeRow(200, y: 40) + [["op": "props", "id": 202, "set": ["contextPopover": "actions"]], ["op": "children", "id": 1, "ids": [10, 200]]]
        XCTAssertTrue(try appliedAsRowFill(p, built))
        XCTAssertNotNil(p.listRowDependencies, "the menu pass keeps the rows' cache")
        let moved: [[String: Any]] = [
            ["op": "create", "id": 240, "kind": "view"], ["op": "children", "id": 1, "ids": [10, 240, 200]],
            ["op": "frame", "id": 240, "x": 0, "y": 40, "w": 300, "h": 40], ["op": "frame", "id": 200, "x": 0, "y": 80, "w": 300, "h": 40],
        ]
        XCTAssertTrue(isRowFill(p, moved))
        XCTAssertTrue(try appliedAsRowFill(p, moved))
    }

    /// A swipe row a script scrolled down keeps its reader's place as any scroller does (CSS scroll anchoring): a
    /// batch in its rows runs the page passes, as one in a list's nested scroller does.
    func testASwipeRowScrolledDownIsAnchored() throws {
        let p = try laidOutPresenter()
        defer { p.reset() }
        // Row 200's strip is 80 tall, its body 40 down it
        p.apply(wireBatch(swipeRow(200, y: 40) + [
            ["op": "children", "id": 1, "ids": [10, 200]], ["op": "frame", "id": 201, "x": 0, "y": 0, "w": 390, "h": 80],
            ["op": "frame", "id": 202, "x": 0, "y": 40, "w": 300, "h": 40], ["op": "content", "id": 200, "w": 390, "h": 80],
        ]))
        let row = try XCTUnwrap(p.views[200])
        row.needScroll()
        let sv = try XCTUnwrap(row.scrollView)
        sv.contentOffset.y = 40
        // A 20-point box comes in above the body
        let insert: [[String: Any]] = [
            ["op": "create", "id": 204, "kind": "view"], ["op": "children", "id": 201, "ids": [204, 202, 203]],
            ["op": "frame", "id": 204, "x": 0, "y": 0, "w": 300, "h": 20], ["op": "frame", "id": 202, "x": 0, "y": 60, "w": 300, "h": 40],
            ["op": "frame", "id": 201, "x": 0, "y": 0, "w": 390, "h": 100], ["op": "content", "id": 200, "w": 390, "h": 100],
        ]
        XCTAssertFalse(isRowFill(p, insert))
        p.apply(wireBatch(insert))
        XCTAssertEqual(sv.contentOffset.y, 60, "the body stays where the reader saw it")
        sv.contentOffset.y = 0
        let body: [[String: Any]] = [["op": "props", "id": 202, "set": ["accessibilityLabel": "Lunch"]]]
        XCTAssertTrue(isRowFill(p, body), "at its start it has no anchor to keep")
    }

    /// A row that leaves with its swipe row's scroll view runs no edge pass: no registration names that scroll view.
    func testARowLeavingWithItsSwipeRowsScrollViewRunsNoEdgePass() throws {
        guard #available(iOS 26.0, *) else { throw XCTSkip("scroll edge element interactions are iOS 26's") }
        guard let scene = hostedWindowScene() else { throw missing("scene", "a scroll edge element interaction needs a window") }
        let window = UIWindow(windowScene: scene)
        window.frame = CGRect(x: 0, y: 0, width: 300, height: 300)
        window.makeKeyAndVisible()
        let p = presenter()
        window.addSubview(p.viewport)
        defer { p.reset(); window.isHidden = true }
        p.viewport.frame = window.bounds
        // Row 260 holds swipe row 200
        p.apply(wireBatch([["op": "frame", "id": 30, "x": 0, "y": 0, "w": 300, "h": 300], ["op": "create", "id": 260, "kind": "view"]]
            + swipeRow(200, y: 0) + [["op": "children", "id": 260, "ids": [200]], ["op": "children", "id": 1, "ids": [10, 260]],
                                     ["op": "frame", "id": 260, "x": 0, "y": 40, "w": 300, "h": 40]]))
        let row = try XCTUnwrap(p.views[200])
        row.needScroll()
        XCTAssertNotNil(row.scrollView?.window)
        // The edge pass that mounting queued runs first, so a later window move can queue its own
        let viewport = try XCTUnwrap(p.viewport as? Viewport)
        waitForMainQueue()
        XCTAssertFalse(viewport.edgesOwed)
        // An edge pass gives bar 30 back the interaction it is held to with list 1
        ControlBars.setBarEdgeEffects([(bar: 30, edge: .top, scroller: 1)], in: p)
        let bar = try XCTUnwrap(p.views[30])
        XCTAssertNotNil(bar.edgeInteraction)
        ControlBars.detach(bar)
        let retire: [[String: Any]] = [["op": "children", "id": 1, "ids": [10]]] + [260, 200, 201, 202, 203].map { ["op": "destroy", "id": $0] }
        XCTAssertTrue(isRowFill(p, retire))
        XCTAssertTrue(try appliedAsRowFill(p, retire))
        XCTAssertNil(bar.edgeInteraction, "no edge pass ran")
        p.reachPageEdges()
        XCTAssertNotNil(bar.edgeInteraction)
    }

    /// The menu pass that a row's menu asks for drops the rows cache, which no longer decides the page passes.
    func testAFillOfRowsWithMenusIsARowFill() throws {
        let p = try laidOutPresenter()
        defer { p.reset() }
        let menu: [[String: Any]] = [
            ["op": "create", "id": 200, "kind": "view", "props": ["contextPopover": "actions"]],
            ["op": "children", "id": 1, "ids": [10, 200]], ["op": "frame", "id": 200, "x": 0, "y": 40, "w": 300, "h": 40],
        ]
        XCTAssertTrue(isRowFill(p, menu))
        XCTAssertFalse(p.classifyListRows(wireBatch(menu)).skipsMenus)
        let syncs = p.menus.kept.syncCount
        XCTAssertTrue(try appliedAsRowFill(p, menu))
        XCTAssertEqual(p.menus.kept.syncCount, syncs + 1, "the menu row fill ran the menu pass")
        let plain: [[String: Any]] = [
            ["op": "create", "id": 210, "kind": "view"], ["op": "children", "id": 1, "ids": [10, 200, 210]],
            ["op": "frame", "id": 210, "x": 0, "y": 80, "w": 300, "h": 40],
        ]
        XCTAssertTrue(isRowFill(p, plain))
        XCTAssertTrue(try appliedAsRowFill(p, plain), "a plain fill after a menu row stays a row fill")
        XCTAssertEqual(p.menus.kept.syncCount, syncs + 1, "the plain row fill skipped the menu pass")
    }

    /// A live swipe row that loses its layout box saves its sideways scroll position, and the batch that
    /// restores the box consumes that saved position so a later unrelated batch keeps any newer scroll.
    func testASwipeRowHiddenAndShownInARowsBatchKeepsItsNewSidewaysPlace() throws {
        let p = try laidOutPresenter()
        defer { p.reset() }
        p.apply(wireBatch(swipeRow(200, y: 40) + [["op": "children", "id": 1, "ids": [10, 200]]]))
        let row = try XCTUnwrap(p.views[200])
        row.needScroll()
        let sv = try XCTUnwrap(row.scrollView)
        sv.contentOffset.x = 40

        // Hide row 200 during a full batch (also updating tab 70's face): arms `hiddenScroll` at 40
        p.apply(wireBatch([
            ["op": "style", "id": 200, "style": ["overflow_x": "scroll", "overflow_y": "hidden", "display": "none"]],
            ["op": "frame", "id": 200, "x": 0, "y": 40, "w": 0, "h": 0],
            ["op": "props", "id": 71, "set": ["accessibilityLabel": "Diary"]],
        ]))
        XCTAssertEqual(row.hiddenScroll?.x, 40)
        XCTAssertFalse(row.hasLayoutBox)

        // Show row 200 in a rows-only batch: consumes `hiddenScroll` and restores 40
        let show: [[String: Any]] = [
            ["op": "style", "id": 200, "style": ["overflow_x": "scroll", "overflow_y": "hidden"]],
            ["op": "frame", "id": 200, "x": 0, "y": 40, "w": 300, "h": 40],
        ]
        XCTAssertFalse(isRowFill(p, show), "restoring a live swipe row's box must run scroll restore")
        p.apply(wireBatch(show))
        XCTAssertNil(row.hiddenScroll, "showing the row consumed its saved hidden position")
        XCTAssertEqual(sv.contentOffset.x, 40, accuracy: 0.5)

        // Scroll to 60; an unrelated batch must not snap back to 40
        sv.contentOffset.x = 60
        p.apply(wireBatch([["op": "props", "id": 71, "set": ["accessibilityLabel": "Meals"]]]))
        XCTAssertEqual(sv.contentOffset.x, 60, accuracy: 0.5, "unrelated batch keeps the new scrollLeft")

        // Hiding a live swipe row inside a rows-only batch also captures its current position
        let hideInRows: [[String: Any]] = [
            ["op": "style", "id": 200, "style": ["overflow_x": "scroll", "overflow_y": "hidden", "display": "none"]],
            ["op": "frame", "id": 200, "x": 0, "y": 40, "w": 0, "h": 0],
        ]
        XCTAssertFalse(isRowFill(p, hideInRows), "hiding a live swipe row must capture its scroll position")
        p.apply(wireBatch(hideInRows))
        XCTAssertEqual(row.hiddenScroll?.x, 60, "captured 60 before losing its layout box")
        p.apply(wireBatch(show))
        XCTAssertNil(row.hiddenScroll)
        XCTAssertEqual(sv.contentOffset.x, 60, accuracy: 0.5)

        sv.contentOffset.x = 80
        p.apply(wireBatch([["op": "props", "id": 71, "set": ["accessibilityLabel": "Day"]]]))
        XCTAssertEqual(sv.contentOffset.x, 80, accuracy: 0.5)

        let body: [[String: Any]] = [["op": "props", "id": 202, "set": ["accessibilityLabel": "Lunch"]]]
        XCTAssertTrue(isRowFill(p, body), "once shown again, ordinary row updates are row fills")
    }

    /// Disabling scrolling on a swipe row that owns a route's bottom edge (`setContentScrollView`) runs the
    /// edge pass even in a rows-only batch, so `route.edgeScroll` does not stay pointing at a non-scroller.
    func testDisablingScrollingOnASwipeRowOwningARoutesBottomEdgeClearsEdgeScroll() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "a route's edge registration needs a window") }
        let session = ExactApp.shared.makeSession(label: "swipe-edge-disable")
        session.clock = 0
        let window = UIWindow(windowScene: scene)
        window.frame = CGRect(x: 0, y: 0, width: 400, height: 700)
        let host = UIViewController(), view = ExactView(session: session)
        window.rootViewController = host
        window.makeKeyAndVisible()
        host.view.addSubview(view)
        view.frame = window.bounds
        defer { session.destroy(); window.isHidden = true }
        XCTAssertNil(session.boot(plan: try fixturePlan("SWIPE_ROWS_ROUTE"), size: window.bounds.size).error)
        view.layoutIfNeeded()
        let p = session.presenter
        p.listHost.settle()
        session.drainFill()
        let route = try XCTUnwrap(p.navigationHost.controllers.values.first)
        let row = try XCTUnwrap(p.views.values.first(where: \.sidewaysSwipeRow))
        row.needScroll()
        let sv = try XCTUnwrap(row.scrollView)
        route.setContentScrollView(sv, for: .bottom)
        XCTAssertTrue(p.navigationHost.runOwedScrollEdges(of: route))
        XCTAssertTrue(route.edgeScroll === row, "the swipe row owns the route's bottom edge")

        let disable: [[String: Any]] = [["op": "style", "id": Int(row.id), "style": ["overflow_x": "hidden", "overflow_y": "hidden"]]]
        XCTAssertTrue(p.onlyListRows(wireBatch(disable)), "disabling scrolling on the row is a rows-only batch")
        p.apply(wireBatch(disable))
        XCTAssertNil(row.scrollView, "the row gave up its scroll view")
        XCTAssertNil(route.edgeScroll, "the edge pass cleared the route's stale bottom edge registration")

        // Disabling scrolling on another swipe row that owns no edge leaves `pageGeometryOwed` clear
        let other = try XCTUnwrap(p.views.values.first { $0.sidewaysSwipeRow && $0 !== row })
        other.needScroll()
        p.apply(wireBatch([]))
        let disableOther: [[String: Any]] = [["op": "style", "id": Int(other.id), "style": ["overflow_x": "hidden", "overflow_y": "hidden"]]]
        XCTAssertTrue(p.onlyListRows(wireBatch(disableOther)))
        XCTAssertTrue(p.onlyRowFill(wireBatch(disableOther)))
        p.apply(wireBatch(disableOther))
        XCTAssertNil(other.scrollView)
        XCTAssertFalse(p.pageGeometryOwed, "a non-edge swipe row giving up its scroll view owes no page pass")
    }

    /// Retiring or updating a list row that nests consecutive sideways swipe rows stays a row fill, while
    /// a non-swipe scroller between them still forces the page passes.
    func testRetiringARowWithNestedSidewaysSwipeRowsIsARowFill() throws {
        let p = try laidOutPresenter()
        defer { p.reset() }
        // Row 260 > outer swipe row 200 (strip 201 > body 202) > inner swipe row 220 (strip 221 > body 222)
        let nested: [[String: Any]] = [
            ["op": "create", "id": 260, "kind": "view"],
        ] + swipeRow(200, y: 0) + swipeRow(220, y: 0) + [
            ["op": "children", "id": 202, "ids": [220]],
            ["op": "children", "id": 260, "ids": [200]],
            ["op": "children", "id": 1, "ids": [10, 260]],
            ["op": "frame", "id": 260, "x": 0, "y": 40, "w": 300, "h": 40],
        ]
        p.apply(wireBatch(nested))
        try XCTUnwrap(p.views[200]).needScroll()
        try XCTUnwrap(p.views[220]).needScroll()
        // Rebuild the rows cache while both nested swipe rows exist as views
        p.listRowDependencies = nil
        XCTAssertEqual(p.pageScrollers, [1, 4, 5], "neither sideways swipe row is a page scroller")

        let innerProp: [[String: Any]] = [["op": "props", "id": 222, "set": ["accessibilityLabel": "Nested"]]]
        XCTAssertTrue(isRowFill(p, innerProp), "an op inside two nested swipe rows is a row fill")
        XCTAssertTrue(try appliedAsRowFill(p, innerProp))

        let retireNested: [[String: Any]] = [["op": "children", "id": 1, "ids": [10]]]
            + [260, 200, 201, 202, 203, 220, 221, 222, 223].map { ["op": "destroy", "id": $0] }
        XCTAssertTrue(isRowFill(p, retireNested), "retiring a row with two nested swipe rows is a row fill")
        XCTAssertTrue(try appliedAsRowFill(p, retireNested))

        // A non-swipe scroller between the list and a swipe row is still a page scroller
        let plainScroll = swipeRow(250, y: 0, props: [:]) + swipeRow(270, y: 0) + [
            ["op": "children", "id": 252, "ids": [270]],
            ["op": "children", "id": 1, "ids": [10, 250]],
        ]
        p.apply(wireBatch(plainScroll))
        p.listRowDependencies = nil
        let retireMixed: [[String: Any]] = [["op": "children", "id": 1, "ids": [10]]]
            + [250, 251, 252, 253, 270, 271, 272, 273].map { ["op": "destroy", "id": $0] }
        XCTAssertFalse(isRowFill(p, retireMixed), "a non-swipe scroller between list and swipe row is no row fill")
    }
}
#endif
