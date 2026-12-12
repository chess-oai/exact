// expo/exact#3084: a host-given block's FixedHolder is ranked among the block's
// children one rank under its lowest positive-z direct child, without moving any view.
#if os(iOS)
import UIKit
import XCTest
@testable import ExactKit
@testable import ExactNavigation

final class FixedHolderRankIOSTests: XCTestCase {
    private var window: UIWindow?
    private var presenter: Presenter?
    private var sessions: [ExactSession] = []
    private typealias Box = (id: Int, rank: Int?, fixed: String?, style: [String: Any]?, frame: [Double])

    override func tearDown() {
        while let s = sessions.popLast() { s.destroy() }
        window?.isHidden = true
        (presenter, window) = (nil, nil)
        super.tearDown()
    }

    private func b(_ id: Int, _ r: Int? = nil, _ f: String? = nil, s: [String: Any]? = nil, at rect: [Double] = [0, 0, 200, 200]) -> Box { (id, r, f, s, rect) }
    private func apply(_ ops: [[String: Any]]) { presenter?.apply(wireBatch(ops)) }
    private func op(_ name: String, _ id: Int) -> [String: Any] { ["op": name, "id": id] }
    private func children(_ id: Int, _ ids: [Int]) -> [String: Any] { ["op": "children", "id": id, "ids": ids] }
    private func rank(_ id: Int, _ r: Int) -> [String: Any] { ["op": "rank", "id": id, "rank": r] }
    private func style(_ id: Int, _ s: [String: Any]) -> [String: Any] { ["op": "style", "id": id, "style": s] }
    private func setHost(_ id: Int, _ host: String?) -> [String: Any] { host.map { ["op": "props", "id": id, "set": ["fixedHost": $0]] } ?? ["op": "props", "id": id, "clear": ["fixedHost"]] }
    private func flyOps(_ id: Int, from: Int) -> [[String: Any]] { [["op": "flight", "id": id, "from": from], ["op": "present", "id": id, "property": "flight", "x": 0.5, "y": 0.0]] }
    private func v(_ id: UInt32) throws -> NodeView { try XCTUnwrap(presenter?.views[id]) }
    private func holder(_ id: UInt32) throws -> FixedHolder { try XCTUnwrap(try v(id).superview as? FixedHolder) }
    private func node(_ s: ExactSession, _ id: String) throws -> NodeView { try XCTUnwrap(s.presenter.views.values.first { $0.props["testId"] == id }) }
    private func hasNode(_ s: ExactSession, _ id: String) -> Bool { s.presenter.views.values.contains { $0.props["testId"] == id } }
    private func hit(_ x: Double = 50, _ y: Double = 50) -> UIView? { window?.hitTest(CGPoint(x: x, y: y), with: nil) }
    private func add(_ boxes: [Box], _ lists: [(Int, [Int])] = [], roots: [Int]? = nil, before: [[String: Any]] = []) {
        var ops = before
        for x in boxes {
            ops.append(["op": "create", "id": x.id, "kind": "view", "props": x.fixed.map { ["testId": "n\(x.id)", "fixedHost": $0] } ?? ["testId": "n\(x.id)"]])
            if let r = x.rank { ops.append(rank(x.id, r)) }
            if let s = x.style { ops.append(style(x.id, s)) }
        }
        for (parent, ids) in lists { ops.append(children(parent, ids)) }
        if let roots { ops.append(["op": "roots", "ids": roots]) }
        for x in boxes { ops.append(["op": "frame", "id": x.id, "x": x.frame[0], "y": x.frame[1], "w": x.frame[2], "h": x.frame[3]]) }
        apply(ops)
    }
    private func addSeq(_ first: Box, _ second: Box, under base: [Int], before: [[String: Any]] = []) {
        add([first], [(1, base + [first.id])], before: before)
        add([second], [(1, base + [first.id, second.id])])
    }
    private func center(_ view: UIView, in w: UIWindow) -> CGPoint { view.convert(CGPoint(x: view.bounds.midX, y: view.bounds.midY), to: w) }
    private func rowPoint(_ row: UIView, in w: UIWindow) -> CGPoint { row.convert(CGPoint(x: row.bounds.maxX - 24, y: row.bounds.midY), to: w) }
    private func makeWindow(_ frame: CGRect, scene: UIWindowScene?, root: UIViewController?) -> UIWindow {
        let w = scene.map { UIWindow(windowScene: $0) } ?? UIWindow(frame: frame)
        (w.frame, w.rootViewController, window) = (frame, root, w)
        w.makeKeyAndVisible()
        return w
    }
    @discardableResult private func mountBare(_ boxes: [Box], _ lists: [(Int, [Int])], roots: [Int] = [1], scene: UIWindowScene? = nil) -> Presenter {
        let p = Presenter(), frame = CGRect(x: 0, y: 0, width: 400, height: 400)
        presenter = p
        let w = makeWindow(frame, scene: scene, root: scene.map { _ in UIViewController() }), mount: UIView = w.rootViewController?.view ?? w
        for view in [p.viewport, p.fixedOverlay.viewportHolder] { view.frame = frame; mount.addSubview(view) }
        add(boxes, lists, roots: roots)
        return p
    }
    private func bootFixture(_ label: String, scene: UIWindowScene, height: CGFloat? = nil) throws -> (ExactSession, UIWindow) {
        let session = ExactApp.shared.makeSession(label: label), host = UIViewController(), view = ExactView(session: session)
        sessions.append(session)
        let w = makeWindow(scene.coordinateSpace.bounds, scene: scene, root: host), size = CGSize(width: w.bounds.width, height: height ?? w.bounds.height)
        host.view.addSubview(view)
        XCTAssertNil(session.boot(plan: try fixturePlan("FIXED_OVERLAY_ROUTE"), size: size).error)
        view.frame = CGRect(origin: .zero, size: size)
        view.layoutIfNeeded()
        waitFor("route mounted and settled", cap: 30) { session.presenter.navigationHost.primaryNavigation?.topViewController is RouteController && !Agent(session: session).nativeInFlight() && !session.ownerInFlight }
        return (session, w)
    }

    private func assertOver(_ hi: UIView, _ lo: UIView, _ x: Double = 50, _ y: Double = 50, hit t: UIView, f: StaticString = #filePath, l: UInt = #line) {
        XCTAssertGreaterThan(hi.layer.zPosition, lo.layer.zPosition, file: f, line: l)
        XCTAssertTrue(hit(x, y)?.isDescendant(of: t) == true, file: f, line: l)
    }
    private func assertDepthZero(_ h: FixedHolder, _ x: Double = 50, _ y: Double = 50, hit t: UIView, f: StaticString = #filePath, l: UInt = #line) {
        XCTAssertEqual(h.layer.zPosition, 0, file: f, line: l)
        XCTAssertTrue(hit(x, y)?.isDescendant(of: t) == true, file: f, line: l)
    }
    private func assertGhost(_ h: FixedHolder, _ ghost: UIView, at index: Int, front: UIView, f: StaticString = #filePath, l: UInt = #line) {
        XCTAssertEqual(h.subviews.firstIndex(of: ghost), index, file: f, line: l)
        XCTAssertTrue(NodeView.hitOrder(h.subviews).first === front, file: f, line: l)
        if front !== ghost { XCTAssertTrue(hit() === front, file: f, line: l) }
    }
    private func assertOverlayInRoute(_ overlay: NodeView, route: NodeView, f: StaticString = #filePath, l: UInt = #line) throws -> FixedHolder {
        let h = try XCTUnwrap(overlay.superview as? FixedHolder, "overlay should remain in FixedHolder", file: f, line: l)
        XCTAssertTrue(h.superview === route, file: f, line: l)
        XCTAssertEqual(overlay.props["fixedHost"], "block:\(route.id):\(route.id)", file: f, line: l)
        return h
    }
    private func pixelRGB(at pt: CGPoint = CGPoint(x: 50, y: 50)) throws -> (r: UInt8, g: UInt8, b: UInt8) {
        let w = try XCTUnwrap(window), fmt = UIGraphicsImageRendererFormat()
        (fmt.scale, fmt.preferredRange) = (1, .standard)
        var drawn = false, px = [UInt8](repeating: 0, count: 4)
        let img = try XCTUnwrap(UIGraphicsImageRenderer(bounds: w.bounds, format: fmt).image { _ in drawn = w.drawHierarchy(in: w.bounds, afterScreenUpdates: true) }.cgImage)
        XCTAssertTrue(drawn, "window hierarchy failed to draw")
        let crop = CGRect(x: max(0, min(Int(pt.x.rounded()), img.width - 1)), y: max(0, min(Int(pt.y.rounded()), img.height - 1)), width: 1, height: 1)
        let ctx = try XCTUnwrap(CGContext(data: &px, width: 1, height: 1, bitsPerComponent: 8, bytesPerRow: 4, space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        ctx.draw(try XCTUnwrap(img.cropping(to: crop)), in: CGRect(x: 0, y: 0, width: 1, height: 1))
        return (px[0], px[1], px[2])
    }
    private func pressAndWait(_ s: ExactSession, _ buttonId: String, _ label: String, cap: TimeInterval = 10, until ready: @escaping () -> Bool) throws {
        let agent = Agent(session: s)
        s.presenter.press(try node(s, buttonId).id)
        waitFor(label, cap: cap) { ready() && !agent.nativeInFlight() && !s.ownerInFlight }
    }
    private func runTouchRoute(_ label: String, scene: UIWindowScene, push buttonId: String? = nil, route routeId: String, prefix: String = "") throws {
        let touch = try TouchRunner(self)
        defer { touch.connection.cancel() }
        let (session, w) = try bootFixture(label, scene: scene), agent = Agent(session: session), id = { prefix + $0 }
        if let buttonId { try pressAndWait(session, buttonId, "\(buttonId) pushed", cap: 15) { session.presenter.navigationHost.primaryNavigation?.viewControllers.count == 2 } }
        let route = try node(session, routeId), scroll = try node(session, id("rows")), row0 = try node(session, id("row-0"))
        w.layoutIfNeeded()
        let rowSample = rowPoint(row0, in: w)
        XCTAssertGreaterThan(try pixelRGB(at: rowSample).r, 220, "row-0 should start bright pink (#FFE0EA)")
        try pressAndWait(session, id("show"), "overlay mounted") { self.hasNode(session, id("overlay")) }
        waitForMainQueue()
        w.layoutIfNeeded()
        waitFor("overlay settled before agreement", cap: 10) { !agent.nativeInFlight() && agent.settle() == nil && !session.ownerInFlight }
        let close = try node(session, id("close")), panel = try node(session, id("panel")), h = try assertOverlayInRoute(try node(session, id("overlay")), route: route)
        let scrollRect = scroll.convert(scroll.bounds, to: w), panelRect = panel.convert(panel.bounds, to: w), diag = "holder.z:\(h.layer.zPosition) scroll.z:\(scroll.layer.zPosition)"
        XCTAssertTrue(scroll.superview === route && scrollRect.contains(rowSample) && !panelRect.contains(rowSample), "rowSample must lie in dimmed row outside panel")
        XCTAssertLessThan(try pixelRGB(at: rowSample).r, 160, "row-0 pixels should be dimmed; \(diag)")
        XCTAssertGreaterThan(h.layer.zPosition, scroll.layer.zPosition, "holder should rank above scroll; \(diag)")
        let report = try XCTUnwrap(agent.agreement(limit: 20_000)["agreement"] as? [String: Any]), closeCenter = center(close, in: w)
        XCTAssertEqual(report["complete"] as? Bool, true, "layout agree incomplete: \(report)")
        XCTAssertEqual(try XCTUnwrap(report["counts"] as? [String: Int]), [:], "layout agree disagreements: \(report["disagreements"] ?? [])")
        XCTAssertTrue(scrollRect.contains(closeCenter) && w.hitTest(closeCenter, with: nil)?.isDescendant(of: close) == true, "hitTest missed Close; \(diag)")
        touch.waitForWindow(w)
        var tapReq = try TouchRunner.aim(w.convert(closeCenter, to: try XCTUnwrap(w.windowScene).coordinateSpace), in: w)
        tapReq["op"] = "tap"
        XCTAssertEqual(try touch.ask(tapReq)["done"] as? Bool, true, "TouchRunner tap at Close failed")
        waitFor("overlay closed by TouchRunner tap", cap: 10) { !self.hasNode(session, id("overlay")) }
        try pressAndWait(session, id("show"), "overlay reopened") { self.hasNode(session, id("overlay")) }
        w.layoutIfNeeded()
        XCTAssertNil(agent.tap(["op": "tap", "id": Int(try node(session, id("close")).id)])["error"])
        waitFor("overlay closed by agent tap", cap: 10) { !self.hasNode(session, id("overlay")) }
        w.layoutIfNeeded()
        XCTAssertGreaterThan(try pixelRGB(at: rowSample).r, 220)
    }
    func testRootRouteOverlayCoversScrollAndTakesTaps() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "hosted window scene required") }
        guard ProcessInfo.processInfo.environment["EXACT_TOUCH_PORT"] != nil else { throw missing("touch", "touch runner required") }
        try runTouchRoute("fixed-root", scene: scene, route: "route-home")
    }
    func testPushedRouteOverlayCoversScrollAndTakesTaps() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "hosted window scene required") }
        guard ProcessInfo.processInfo.environment["EXACT_TOUCH_PORT"] != nil else { throw missing("touch", "touch runner required") }
        try runTouchRoute("fixed-pushed", scene: scene, push: "go-detail", route: "route-detail", prefix: "detail-")
    }
    func testNavigationScrollRouteOverlayCoversScrollAndTakesTaps() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "hosted window scene required") }
        guard ProcessInfo.processInfo.environment["EXACT_TOUCH_PORT"] != nil else { throw missing("touch", "touch runner required") }
        try runTouchRoute("fixed-navscroll", scene: scene, push: "go-navscroll", route: "route-navscroll", prefix: "ns-")
    }
    func testSecondFixedInsideScrollUnranksHolderAndRestoresRankWhenDestroyed() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "hosted window scene required") }
        let (session, w) = try bootFixture("fixed-inner", scene: scene, height: 390)
        let route = try node(session, "route-home"), rows = try node(session, "rows"), row0 = try node(session, "row-0")
        w.layoutIfNeeded()
        let rowSample = rowPoint(row0, in: w)
        XCTAssertGreaterThan(try pixelRGB(at: rowSample).r, 220)
        try pressAndWait(session, "toggle-inner", "inner fixed mounted") { self.hasNode(session, "inner-fixed") }
        try pressAndWait(session, "show", "overlay mounted alongside inner fixed") { self.hasNode(session, "overlay") }
        w.layoutIfNeeded()
        let overlay = try node(session, "overlay"), close = try node(session, "close"), panel = try node(session, "panel"), h = try assertOverlayInRoute(overlay, route: route)
        XCTAssertEqual(h.subviews, [try node(session, "inner-fixed"), overlay])
        let closeCenter = center(close, in: w)
        assertDepthZero(h, Double(closeCenter.x), Double(closeCenter.y), hit: rows)
        try pressAndWait(session, "toggle-inner", "inner fixed destroyed") { !self.hasNode(session, "inner-fixed") }
        w.layoutIfNeeded()
        XCTAssertTrue(try assertOverlayInRoute(overlay, route: route) === h && !panel.convert(panel.bounds, to: w).contains(rowSample))
        XCTAssertLessThan(try pixelRGB(at: rowSample).r, 160)
        assertOver(h, rows, Double(closeCenter.x), Double(closeCenter.y), hit: close)
    }
    func testUnqualifyingHoldersStayAtDepthZero() throws {
        for (host, fixedRank, hitsFixed) in [("block:1:1", 1, false), ("block:1:1", -2, false), ("cb:1:1", 4, false), ("viewport:1", 4, true)] {
            mountBare([b(1), b(2, 1), b(3, fixedRank, host)], [(1, [2, 3])])
            assertDepthZero(try holder(3), hit: hitsFixed ? try v(3) : try v(2))
        }
        mountBare([b(1), b(2, 1), b(3, 4, "block:1:1"), b(4, 4, "block:1:2", at: [0, 0, 50, 50])], [(2, [4]), (1, [2, 3])])
        assertDepthZero(try holder(3), 100, 100, hit: try v(2))
    }
    func testBlockHolderRanksAmongChildrenByLowestPositiveRank() throws {
        let ranks = [0, 1, 2, 4, 10]
        mountBare([b(1, at: [0, 0, 300, 100]), b(7, 4, "block:1:1", at: [0, 0, 300, 100])]
            + ranks.enumerated().map { b($0.offset + 2, $0.element, at: [Double($0.offset * 60), 0, 60, 100]) }, [(1, [2, 3, 4, 5, 6, 7])])
        for (i, r) in ranks.enumerated() {
            let child = try v(UInt32(i + 2))
            assertOver(r < 4 ? try holder(7) : child, r < 4 ? child : try holder(7), Double(i * 60 + 30), 50, hit: r < 4 ? try v(7) : child)
        }
        // Without a FixedHolder or nav container, a rank-1 sibling still lifts a rank-0 `.besideRoutes` sibling.
        mountBare([b(1, at: [0, 0, 300, 100]), b(2, 1, at: [0, 0, 100, 100]), b(3, 2, at: [100, 0, 100, 100]), b(5, 0, at: [0, 0, 100, 100])], [(1, [5, 2, 3])])
        let moved = try v(5)
        moved.navigationPaint = .besideRoutes
        PaintOrder.changed(try v(1))
        assertOver(moved, try v(2), hit: moved)
        // A plane-1 FixedHolder alone does not supply the navigation plane; with rank-1 present it beats both under rank 2.
        add([b(4, 2, "block:1:1", at: [0, 0, 300, 100])], [(1, [5, 3, 4])])
        XCTAssertEqual(moved.layer.zPosition, 0)
        for includeRank1 in [false, true] {
            if includeRank1 {
                apply([children(1, [5, 2, 3, 4]), ["op": "frame", "id": 5, "x": 200.0, "y": 0.0, "w": 100.0, "h": 100.0]])
                XCTAssertTrue(try moved.layer.zPosition > v(2).layer.zPosition && hit(250, 50) === v(4))
            }
            assertOver(try holder(4), moved, hit: try v(4))
            assertOver(try v(3), try holder(4), 150, 50, hit: try v(3))
        }
    }
    func testTwoBoxesLowestDecidesAndLifecycleTransitionsUpdatePlane() throws {
        mountBare([b(10, at: [0, 0, 400, 200]), b(1), b(2, at: [200, 0, 200, 200]), b(11, 2, at: [0, 0, 100, 200]), b(12, 4, at: [100, 0, 100, 200]),
            b(21, 1), b(30, 6, "block:1:1"), b(31, 4, "block:1:1")], [(1, [11, 12, 30, 31]), (2, [21]), (10, [1, 2])], roots: [10])
        let h1 = try holder(31)
        XCTAssertEqual(h1.subviews, [try v(31), try v(30)])
        assertOver(h1, try v(11), hit: try v(30))
        assertOver(try v(12), h1, 150, 50, hit: try v(12))
        apply([rank(31, 1)])
        assertDepthZero(h1, hit: try v(11))
        apply([rank(31, 4)])
        assertOver(h1, try v(11), hit: try v(30))
        apply([op("destroy", 30)])
        XCTAssertGreaterThan(h1.layer.zPosition, try v(11).layer.zPosition)
        apply([setHost(31, "block:2:2"), children(1, [11, 12]), children(2, [21, 31])])
        let h2 = try holder(31), zBefore = h2.layer.zPosition
        XCTAssertTrue(h2 !== h1)
        assertDepthZero(h1, hit: try v(11))
        assertOver(h2, try v(21), 250, 50, hit: try v(31))
        apply([op("destroy", 31)])
        XCTAssertTrue(try h2.entries.isEmpty && h2.layer.zPosition == zBefore && hit(250, 50) === v(21))
        add([b(32, 1, "block:2:2")], [(2, [21, 32])])
        assertDepthZero(h2, 250, 50, hit: try v(21))
    }
    func testTieOrderAfterRestoreAndOverflowChange() throws {
        for initialRank in [1, 4] {
            mountBare([b(1), b(2, initialRank, "block:1:1"), b(3, 2, "block:1:1")], [(1, [2, 3])])
            apply(initialRank == 1 ? [setHost(2, nil)] : [setHost(2, nil), rank(2, 1)])
            assertOver(try holder(3), try v(2), hit: try v(3))
        }
        mountBare([b(1), b(2, -2, "block:1:1"), b(3, 0, "block:1:1")], [(1, [2, 3])])
        apply([setHost(3, nil)])
        assertDepthZero(try holder(2), hit: try v(3))
        let auto: [String: Any] = ["overflow_y": "auto"]
        for (scrollRank, fixedRank, wantCover) in [(1, 2, 60.0), (1, 4, 60.0), (4, 4, 0.0), (1, 1, 0.0)] {
            let p = mountBare([b(1), b(2, scrollRank, s: auto), b(4, at: [0, 20, 200, 40]), b(3, fixedRank, "block:1:1", at: [0, 140, 200, 60])], [(2, [4]), (1, [2, 3])])
            XCTAssertEqual(p.pinnedCover(over: try XCTUnwrap(try v(2).scrollView), field: try v(4)), wantCover, accuracy: 1)
        }
        // Overflow visible <-> auto preserves paint/hit order and fixedOverlay.covers; restore also preserves pinnedCover.
        mountBare([b(1), b(4, 1, at: [0, 0, 100, 200]), b(2, 6, at: [100, 0, 100, 200]), b(3, 4, "block:1:1")], [(1, [4, 2, 3])])
        for phase in 0..<2 {
            if phase == 1 {
                apply([style(1, auto)])
                XCTAssertTrue(hit(50, 50) === (try v(3)))
                apply([style(1, ["overflow_y": "visible"])])
                XCTAssertNil(try v(1).scroll)
            }
            assertOver(try v(2), try holder(3), 150, 50, hit: try v(2))
            assertOver(try holder(3), try v(4), 50, 50, hit: try v(3))
        }
        func covers(_ p: Presenter, _ s: UInt32) throws -> Bool { p.fixedOverlay.covers(try XCTUnwrap(try v(s).scrollView), via: try holder(3)) }
        let pAuto = mountBare([b(1, s: auto), b(2, 1, s: auto), b(4, at: [0, 20, 200, 40]), b(3, 4, "block:1:1", at: [0, 140, 200, 60])], [(2, [4]), (1, [2, 3])])
        apply([style(1, ["overflow_y": "visible"])])
        XCTAssertTrue(try covers(pAuto, 2))
        XCTAssertEqual(pAuto.pinnedCover(over: try XCTUnwrap(try v(2).scrollView), field: try v(4)), 60, accuracy: 1)
        // Even when a ranked FixedHolder precedes the scroller in subviews, pinnedCover still checks covers(_:via:).
        let hAuto = try holder(3)
        try v(1).sendSubviewToBack(hAuto)
        XCTAssertLessThan(try XCTUnwrap(try v(1).subviews.firstIndex(of: hAuto)), try XCTUnwrap(try v(1).subviews.firstIndex(of: try v(2))))
        XCTAssertEqual(pAuto.pinnedCover(over: try XCTUnwrap(try v(2).scrollView), field: try v(4)), 60, accuracy: 1)
        // Out-of-batch needScroll() on a swipeOwner block keeps its FixedHolder raised and visible to pinnedCover.
        let pSwipe = mountBare([b(1, s: auto), b(4, at: [0, 20, 200, 40]), b(3, 4, "block:1:1", at: [0, 140, 200, 60])], [(1, [4, 3])])
        let block = try v(1)
        block.swipeOwner = true
        apply([style(1, ["overflow_y": "visible"]), style(1, auto)])
        XCTAssertTrue(block.scrollDormant && block.scrollView == nil)
        block.needScroll()
        let swipedScroll = try XCTUnwrap(block.scrollView)
        XCTAssertTrue(block.subviews.last === (try holder(3)))
        XCTAssertEqual(pSwipe.pinnedCover(over: swipedScroll, field: try v(4)), 60, accuracy: 1)
        for fromHost in ["block:1:1", "viewport:1"] {
            let pRestore = mountBare([b(1), b(2, 1, fromHost, s: auto), b(4, at: [0, 20, 200, 40]), b(3, 4, "block:1:1", at: [0, 140, 200, 60])], [(2, [4]), (1, [2, 3])])
            apply([setHost(2, nil)])
            XCTAssertTrue(try covers(pRestore, 2))
            XCTAssertEqual(pRestore.pinnedCover(over: try XCTUnwrap(try v(2).scrollView), field: try v(4)), 60, accuracy: 1)
        }
        // A fixed box covering a scroll inside a sibling fixed box of the same block holder still counts as covering it.
        let pSame = mountBare([b(1), b(2, 2, "block:1:1"), b(4, 1, s: auto), b(5, at: [0, 20, 200, 40]), b(3, 4, "block:1:1", at: [0, 140, 200, 60])], [(4, [5]), (2, [4]), (1, [2, 3])])
        XCTAssertTrue(try covers(pSame, 4))
    }
    func testFlightLiftAndLandRecomputeBlockHolderPlane() throws {
        let prevMotion = DisplayPreferences.agent
        defer { DisplayPreferences.agent = prevMotion }
        DisplayPreferences.agent = (reducedMotion: false, reducedTransparency: false)
        let p = mountBare([b(1), b(2, 2), b(9, at: [10, 10, 40, 40]), b(30, 2, "block:1:1", at: [0, 0, 100, 200]), b(31, 4, "block:1:1", at: [100, 0, 100, 200])], [(1, [2, 9, 30, 31])])
        let flyer = try v(30), h = try holder(31), vp = p.fixedOverlay.viewportHolder
        assertOver(try v(2), h, 150, 100, hit: try v(2))
        apply(flyOps(30, from: 9))
        XCTAssertTrue(p.flightHost.isFlying(flyer) && flyer.superview !== h)
        assertOver(h, try v(2), 150, 100, hit: try v(31))
        apply([op("land", 30)])
        XCTAssertTrue(flyer.superview === h)
        assertOver(try v(2), h, 150, 100, hit: try v(2))
        // Peer rank changes, fixedHost moves, and restores move a flying box's slot instead of its FlightLayer view.
        add([b(50, 2, "viewport:1", at: [0, 0, 100, 100]), b(51, 4, "viewport:1", at: [0, 0, 100, 100])], [(1, [2, 9, 30, 31, 50, 51])])
        let vpFlyer = try v(50)
        apply(flyOps(50, from: 9))
        let vpSlot = try XCTUnwrap(p.flightHost.slot(of: vpFlyer))
        XCTAssertTrue(p.flightHost.isFlying(vpFlyer) && vpFlyer.superview !== vp && vpSlot.superview === vp)
        apply([rank(51, 6)])
        XCTAssertTrue(p.flightHost.isFlying(vpFlyer) && vpFlyer.superview !== vp && vpSlot.superview === vp)
        XCTAssertEqual(vp.subviews, [vpSlot, try v(51)])
        apply([op("land", 50)])
        XCTAssertEqual(vp.subviews, [vpFlyer, try v(51)])

        // Block-fixed peer dropping below the flying box reorders the slot after it while leaving the flyer in flight.
        apply(flyOps(30, from: 9))
        let blockSlot = try XCTUnwrap(p.flightHost.slot(of: flyer))
        XCTAssertTrue(p.flightHost.isFlying(flyer) && flyer.superview !== h && blockSlot.superview === h)
        apply([rank(31, 1)])
        XCTAssertTrue(p.flightHost.isFlying(flyer) && flyer.superview !== h && blockSlot.superview === h)
        XCTAssertEqual(h.subviews, [try v(31), blockSlot])
        apply([op("land", 30)])
        XCTAssertEqual(h.subviews, [try v(31), flyer])
        apply([rank(31, 4)])

        // Moving fixedHost while flying moves only the slot between holders; landing places the view in the new holder.
        apply(flyOps(30, from: 9))
        let movedSlot = try XCTUnwrap(p.flightHost.slot(of: flyer))
        apply([setHost(30, "viewport:1")])
        XCTAssertTrue(p.flightHost.isFlying(flyer) && flyer.superview !== h && flyer.superview !== vp)
        XCTAssertTrue(movedSlot.superview === vp && !h.subviews.contains(movedSlot))
        assertOver(h, try v(2), 150, 100, hit: try v(31))
        apply([op("land", 30)])
        XCTAssertTrue(flyer.superview === vp)

        // Clearing fixedHost while flying restores only the slot to the authored parent below the ranked block holder.
        apply([setHost(30, "block:1:1")])
        XCTAssertTrue(flyer.superview === h)
        apply(flyOps(30, from: 9))
        let rootBlock = try v(1)
        let restoredSlot = try XCTUnwrap(p.flightHost.slot(of: flyer))
        apply([setHost(30, nil)])
        XCTAssertTrue(p.flightHost.isFlying(flyer) && flyer.superview !== h && flyer.superview !== rootBlock)
        XCTAssertTrue(restoredSlot.superview === rootBlock && !h.subviews.contains(restoredSlot))
        XCTAssertLessThan(try XCTUnwrap(rootBlock.subviews.firstIndex(of: restoredSlot)), try XCTUnwrap(rootBlock.subviews.firstIndex(of: h)))
        apply([op("land", 30)])
        XCTAssertTrue(flyer.superview === rootBlock)
    }
    func testExitingLifecycleDetachesNestedFixedKeepsFadingPlaneAndResetsCleanly() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "hosted window scene required") }
        let p = mountBare([b(1), b(2, 1, s: ["background_color": [255, 0, 0, 255]]), b(13, 0),
            b(14, 6, "block:1:13", s: ["background_color": [0, 255, 0, 255]]), b(15, 4, "block:1:1", s: ["background_color": [0, 0, 255, 255]])], [(13, [14]), (2, [13]), (1, [2, 15])], scene: scene)
        let inner = try v(14), h = try holder(15), vp = p.fixedOverlay.viewportHolder, base = [2, 41, 40]
        assertDepthZero(h, hit: try v(2))
        apply([op("exit", 13), children(2, [])])
        XCTAssertTrue(try h.layer.zPosition == 0 && pixelRGB().r > 200)
        apply([op("destroy", 13)])
        XCTAssertTrue(try inner.superview == nil && pixelRGB().b > 200)
        assertOver(h, try v(2), hit: try v(15))
        apply([op("destroy", 15), children(1, [2])])
        XCTAssertTrue(try h.subviews.isEmpty && pixelRGB().r > 200)
        // Destroying an exiting direct fixed box with a nested fixed child leaves an unqualifying holder at depth 0.
        add([b(60, 4, "block:1:1"), b(61, 6, "block:1:60")], [(60, [61]), (1, [2, 60])])
        let nestedChild = try v(61)
        assertDepthZero(h, hit: try v(2))
        apply([op("exit", 60), children(1, [2])])
        apply([op("destroy", 60)])
        XCTAssertTrue(nestedChild.superview == nil && h.layer.zPosition == 0)
        // Pending rank + exit updates holder plane and keeps block tie order stable across a later join.
        add([b(30, 4, "block:1:1"), b(31, 6, "block:1:1"), b(40, at: [200, 0, 200, 200]), b(41, 4)], [(1, base + [30, 31])])
        let fading = try v(30)
        XCTAssertLessThan(h.layer.zPosition, try v(41).layer.zPosition)
        apply([rank(30, 8), op("exit", 30)])
        XCTAssertTrue(try h.layer.zPosition > v(41).layer.zPosition && fading.layer.zPosition > v(31).layer.zPosition)
        apply([setHost(31, "block:40:40"), children(1, base), children(40, [31])])
        XCTAssertGreaterThan(h.layer.zPosition, try v(41).layer.zPosition)
        apply([op("destroy", 30)])
        XCTAssertNil(fading.superview)
        addSeq(b(33, 6, "block:1:1"), b(34, 4, "block:1:1"), under: base)
        let b33 = try v(33), b34 = try v(34)
        apply([rank(33, 4), op("exit", 33)])
        XCTAssertEqual(h.subviews, [b34, b33])
        add([b(35, 8, "block:1:1")], [(1, base + [34, 35])])
        XCTAssertEqual(h.subviews, [b34, try v(35), b33])
        apply([op("destroy", 33), op("destroy", 34), op("destroy", 35), children(1, base)])
        for (fromRank, toRank, wantAbove) in [(4, 1, false), (1, 4, true)] {
            add([b(32, fromRank, "block:1:1")], [(1, base + [32])])
            apply([rank(32, toRank), op("exit", 32), children(1, base)])
            XCTAssertEqual(h.layer.zPosition > (try v(2).layer.zPosition), wantAbove, "rank \(fromRank)->\(toRank) + exit")
            apply([op("destroy", 32)])
        }
        // Viewport ghost order and descendant exit lifetime: 6->4, 2->4, equal-rank, replacement, raised tie, nested exit.
        for (startA, endA) in [(6, 4), (2, 4)] {
            addSeq(b(50, startA, "viewport:1"), b(51, 4, "viewport:1"), under: base)
            let vpA = try v(50)
            apply([rank(50, endA), op("exit", 50), children(1, base + [51])])
            assertGhost(vp, vpA, at: 1, front: vpA)
            apply([op("destroy", 50), op("destroy", 51)])
        }
        addSeq(b(52, 4, "viewport:1"), b(53, 4, "viewport:1"), under: base)
        let eqA = try v(52), eqB = try v(53)
        apply([op("exit", 52), children(1, base + [53])])
        assertGhost(vp, eqA, at: 0, front: eqB)
        add([b(54, 4, "viewport:1")], [(1, base + [54])], before: [op("destroy", 52), op("exit", 53)])
        assertGhost(vp, eqB, at: 0, front: try v(54))
        addSeq(b(55, 6, "viewport:1"), b(56, 4, "viewport:1"), under: base, before: [op("destroy", 53), op("destroy", 54)])
        let tieA = try v(55), tieB = try v(56)
        apply([op("exit", 55), children(1, base + [56])])
        apply([rank(56, 6)])
        assertGhost(vp, tieA, at: 0, front: tieB)
        add([b(57, 6, "viewport:1"), b(58, 8, "viewport:57"), b(59, 8, "block:1:57"), b(62, 4, "block:1:1")], [(57, [58, 59]), (1, base + [57, 62])], before: [op("destroy", 55), op("destroy", 56)])
        let vpChild = try v(58), blkChild = try v(59)
        XCTAssertEqual(h.layer.zPosition, 0)
        apply([rank(57, 4), op("exit", 57), children(1, base + [62])])
        XCTAssertTrue(vpChild.superview === vp && blkChild.superview === h && h.layer.zPosition == 0)
        apply([op("destroy", 57)])
        XCTAssertTrue(try vpChild.superview == nil && blkChild.superview == nil && h.layer.zPosition > v(2).layer.zPosition)
        add([b(20), b(21, 4, "viewport:20")], [(20, [21]), (1, [2, 20, 40])], before: [op("destroy", 62)])
        let vpFixed = try v(21)
        apply([rank(21, 6), op("exit", 20), children(1, [2, 40])])
        XCTAssertTrue(vpFixed.superview === vp)
        apply([op("destroy", 20)])
        XCTAssertTrue(vpFixed.superview == nil && vp.subviews.isEmpty)
        // Destroying an exiting wrapper with many fixed descendants detaches them and ranks the holder once.
        let many = Array(71...90)
        add([b(70, 0), b(91, 4, "block:1:1")] + many.map { b($0, 6, "block:1:70") }, [(70, many), (2, [70]), (1, base + [91])])
        let manyViews = try many.map { try v(UInt32($0)) }
        apply([rank(71, 8), op("exit", 70), children(2, [])])
        let ranksBefore = p.fixedOverlay.rankCount
        apply([op("destroy", 70)])
        XCTAssertEqual(p.fixedOverlay.rankCount - ranksBefore, 1)
        XCTAssertTrue(try manyViews.allSatisfy { $0.superview == nil } && h.subviews == [v(91)] && h.layer.zPosition > v(2).layer.zPosition)
        // Reset detaches a mounted viewport-fixed child of an exiting wrapper.
        add([b(92), b(93, 4, "viewport:92")], [(92, [93]), (1, base + [91, 92])])
        let vpOrphan = try v(93)
        apply([op("exit", 92), children(1, base + [91])])
        XCTAssertTrue(vpOrphan.superview === vp)
        p.reset()
        XCTAssertTrue(vpOrphan.superview == nil && vp.subviews.isEmpty)
    }

    func testViewportHolderMountsLazilyAndUnmountsWhenEmpty() throws {
        let p = Presenter(), frame = CGRect(x: 0, y: 0, width: 400, height: 400)
        presenter = p
        let w = makeWindow(frame, scene: nil, root: nil)
        let mount = UIView(frame: frame)
        w.addSubview(mount)
        p.viewport.frame = frame
        p.documentMount.frame = frame
        mount.addSubview(p.viewport)
        mount.addSubview(p.documentMount)

        // Ordinary screen without viewport-fixed nodes never mounts viewportHolder.
        add([b(1), b(2, at: [0, 0, 100, 100])], [(1, [2])], roots: [1])
        XCTAssertNil(p.fixedOverlay.viewportHolder.superview, "viewportHolder stays unmounted without fixed nodes")

        // First viewport-fixed node mounts viewportHolder above documentMount and receives hits.
        add([b(3, 4, "viewport:1", at: [20, 20, 80, 80])], [(1, [2, 3])])
        let vp = p.fixedOverlay.viewportHolder
        XCTAssertTrue(vp.superview === mount, "viewportHolder mounts when a viewport-fixed node appears")
        XCTAssertEqual(mount.subviews.firstIndex(of: vp), (mount.subviews.firstIndex(of: p.documentMount) ?? -1) + 1)
        XCTAssertTrue(try hit(50, 50)?.isDescendant(of: v(3)) == true)

        // Clearing fixedHost restores the node and unmounts the empty viewportHolder.
        apply([setHost(3, nil)])
        XCTAssertNil(vp.superview, "viewportHolder unmounts once its last fixed node restores")

        // Re-mounting and destroying also unmounts cleanly.
        apply([setHost(3, "viewport:1")])
        XCTAssertTrue(vp.superview === mount)
        apply([op("destroy", 3)])
        XCTAssertNil(vp.superview, "viewportHolder unmounts once its last fixed node is destroyed")
    }
}
#endif
