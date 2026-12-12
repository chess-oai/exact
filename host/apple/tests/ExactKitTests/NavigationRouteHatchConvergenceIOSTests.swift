#if os(iOS)
import UIKit
import XCTest
@testable import ExactKit
@testable import ExactNavigation

/// Regression tests for `prepareRoutes` re-entrancy validation, retired stack sweep cleanup,
/// finite `hidesBackButton` and sweep-progress convergence, split-detail/list-root projection carry,
/// zero UIKit `UINavigationItem` KVO, and `HostedItemView` edge updates.
final class NavigationRouteHatchConvergenceIOSTests: XCTestCase {
    private var window: UIWindow?
    private var session: ExactSession?

    override func tearDown() {
        endCurrentSession()
        UIView.setAnimationsEnabled(true)
        super.tearDown()
    }

    private func endCurrentSession() {
        session?.destroy()
        session = nil
        window?.isHidden = true
        window?.rootViewController = nil
        window?.windowScene = nil
        window = nil
    }

    private func until(_ what: String, _ seconds: Double = 8, file: StaticString = #filePath, line: UInt = #line, _ done: () -> Bool) {
        let deadline = Date().addingTimeInterval(seconds)
        while !done(), Date() < deadline { RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.01)) }
        XCTAssertTrue(done(), what, file: file, line: line)
    }

    private func node(_ testId: String) -> NodeView? {
        session?.presenter.views.values.first { $0.props["testId"] == testId }
    }

    private func boot(_ fixture: String, in scene: UIWindowScene, frame: CGRect, horizontal: UIUserInterfaceSizeClass? = nil,
                      natives: (any NativeModuleHosting)? = nil) throws -> ExactSession {
        let plan = try fixturePlan(fixture)
        let previousMake = NativeModuleLink.make
        defer { NativeModuleLink.make = previousMake }
        if let natives { NativeModuleLink.make = { natives } }
        let session = ExactApp.shared.makeSession(label: fixture)
        self.session = session
        let view = ExactView(session: session)
        let host = UIViewController()
        let window = UIWindow(windowScene: scene)
        window.frame = frame
        if let horizontal { window.traitOverrides.horizontalSizeClass = horizontal }
        window.rootViewController = host
        window.makeKeyAndVisible()
        host.view.addSubview(view)
        self.window = window
        XCTAssertNil(session.boot(plan: plan, size: window.bounds.size).error)
        view.frame = host.view.bounds
        view.layoutIfNeeded()
        if session.firstDrawMs == nil { session.firstDrawMs = ExactEnv.wall() }
        return session
    }

    private func pushNavBackDetail(in scene: UIWindowScene, natives: RouteHatchBackStub) throws -> (ExactSession, NavigationHost, UINavigationController, RouteController) {
        let session = try boot("NAV_BACK_GUARD", in: scene, frame: CGRect(x: 0, y: 0, width: 393, height: 852), natives: natives)
        let host = session.presenter.navigationHost
        let tabs = try XCTUnwrap(host.tabController)
        session.presenter.press(try XCTUnwrap(node("tab-sessions")).id)
        until("sessions tab selected") { tabs.selectedIndex == 1 && host.primaryNavigation != nil }
        let nav = try XCTUnwrap(tabs.selectedViewController as? UINavigationController)
        session.presenter.press(try XCTUnwrap(node("open-detail")).id)
        until("detail pushed") { nav.stackRoutes.count == 2 && nav.transitionCoordinator == nil && !host.transitioning }
        let detail = try XCTUnwrap(nav.stackRoutes.last as? RouteController)
        return (session, host, nav, detail)
    }

    func testTitleObserverRemovingPredecessorNeverDeliversStaleBackHatch() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "navigation bar requires a hosted window scene") }
        let stub = RouteHatchBackStub()
        var snapshots: [(count: Int, pushed: Bool, hasExactBack: Bool)] = []
        let (session, host, nav, detail) = try pushNavBackDetail(in: scene, natives: stub)
        let root = try XCTUnwrap(nav.stackRoutes.first as? RouteController)
        stub.onRoute = { event, controller, _ in
            guard event == .changed, let vc = controller as? RouteController, vc === detail else { return }
            snapshots.append((
                nav.viewControllers.count,
                vc.pushed,
                vc.navigationItem.backAction?.identifier == NavigationHost.exactBackActionID
            ))
        }
        // Trigger a normal header retitle on detail while root is initially beneath it.
        detail.projectedSource = nil
        detail.projectedFaces = nil
        detail.navigationItem.title = "BeforeRetitle"
        var removedPredecessor = false
        let obs = detail.navigationItem.observe(\.title, options: [.new]) { _, _ in
            guard !removedPredecessor else { return }
            removedPredecessor = true
            nav.setViewControllers([detail], animated: false)
        }
        host.prepareRoutes([root, detail], in: nav)
        obs.invalidate()
        stub.onRoute = nil

        XCTAssertTrue(removedPredecessor, "title observer must fire during retitle")
        XCTAssertFalse(snapshots.isEmpty, "detail must receive a .changed hatch after reconciliation")
        for snap in snapshots {
            XCTAssertFalse(snap.count == 1 && (snap.pushed || snap.hasExactBack),
                           "no .changed hatch may observe stale pushed/backAction on a single-route stack (\(snap))")
        }
        let last = try XCTUnwrap(snapshots.last)
        XCTAssertEqual(last.count, 1)
        XCTAssertFalse(last.pushed)
        XCTAssertFalse(last.hasExactBack)
        _ = session
    }

    func testFiniteFortyOneChangeHidesBackObserverConvergesConsistentBackBeforeHatch() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "navigation bar requires a hosted window scene") }
        let stub = RouteHatchBackStub()
        var hatchSnapshots: [(canGoBack: Bool?, hides: Bool, hasAction: Bool, defers: Int)] = []
        stub.onRoute = { event, controller, _ in
            guard event == .changed, let vc = controller as? RouteController,
                  vc.node.props["testId"] == "route-detail" else { return }
            hatchSnapshots.append((
                vc.projectedSource?.canGoBack,
                vc.navigationItem.hidesBackButton,
                vc.navigationItem.backAction?.identifier == NavigationHost.exactBackActionID,
                vc.hidesBackDeferCount
            ))
        }
        let (session, host, nav, detail) = try pushNavBackDetail(in: scene, natives: stub)
        let root = try XCTUnwrap(nav.stackRoutes.first as? RouteController)
        let backNode = try XCTUnwrap(node("back-detail"))
        session.presenter.apply(wireBatch([
            ["op": "props", "id": Int(backNode.id), "set": ["disabled": "true"], "clear": []],
        ]))
        detail.navigationItem.hidesBackButton = false
        hatchSnapshots.removeAll()
        detail.projectedSource = nil
        detail.projectedHidesBack = nil
        var changes = 0
        let obs = detail.navigationItem.observe(\.hidesBackButton, options: []) { _, _ in
            guard changes < 41 else { return }
            changes += 1
            let setDisabled = (changes % 2 == 0)
            session.presenter.apply(wireBatch([
                ["op": "props", "id": Int(backNode.id),
                 "set": setDisabled ? ["disabled": "true"] : [:],
                 "clear": setDisabled ? [] : ["disabled"]],
            ]))
        }
        host.prepareRoutes([root, detail], in: nav)
        until("finite 41-change hidesBackButton observer converged") {
            changes == 41 && !hatchSnapshots.isEmpty && detail.projectedSource?.canGoBack == true
        }
        obs.invalidate()
        XCTAssertEqual(changes, 41)
        XCTAssertEqual(detail.hidesBackDeferCount, 0)
        XCTAssertFalse(detail.navigationItem.hidesBackButton, "enabled Back after 41 changes must not stay hidden")
        XCTAssertEqual(detail.navigationItem.backAction?.identifier, NavigationHost.exactBackActionID)
        let last = try XCTUnwrap(hatchSnapshots.last)
        XCTAssertEqual(last.canGoBack, true)
        XCTAssertFalse(last.hides, "final .changed hatch must see hidesBackButton == false")
        XCTAssertTrue(last.hasAction, "final .changed hatch must see Exact backAction")
        XCTAssertEqual(last.defers, 0, "converged 41-change observer must reset hidesBackDeferCount before hatch")
    }

    func testRetireStackClearsPendingSweepContinuationAndProjectBackEndSkipsProjection() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "navigation bar requires a hosted window scene") }
        let stub = RouteHatchBackStub()
        let (session, host, nav, detail) = try pushNavBackDetail(in: scene, natives: stub)
        let root = try XCTUnwrap(nav.stackRoutes.first as? RouteController)

        // 1. Retiring a stack with a queued sweep continuation clears prepareSweeps and never clobbers live routes.
        let panelID = host.tabPanels[1]
        let originalChildIDs = host.logicalChildren[panelID] ?? (session.presenter.views[panelID]?.childNodes.map(\.id) ?? [])
        var extraNodeIDs: [UInt32] = []
        var ops: [[String: Any]] = []
        for idx in 0..<8 {
            let routeID = 910_100 + idx * 10
            extraNodeIDs.append(UInt32(routeID))
            ops += [
                ["op": "create", "id": routeID, "kind": "view", "props": ["navigationKey": "retire-extra-\(idx)"]],
                ["op": "create", "id": routeID + 1, "kind": "view", "props": ["semanticTag": "header"]],
                ["op": "create", "id": routeID + 2, "kind": "text", "props": ["text": "Retire \(idx)", "accessibilityRole": "heading"]],
                ["op": "children", "id": routeID + 1, "ids": [routeID + 2]],
                ["op": "children", "id": routeID, "ids": [routeID + 1]],
            ]
        }
        var updatedIDs = originalChildIDs.map(Int.init)
        if let topPos = updatedIDs.firstIndex(of: Int(detail.node.id)) {
            updatedIDs.insert(contentsOf: extraNodeIDs.map(Int.init), at: topPos)
        } else {
            updatedIDs += extraNodeIDs.map(Int.init)
        }
        ops.append(["op": "children", "id": Int(panelID), "ids": updatedIDs])
        session.presenter.apply(wireBatch(ops))
        until("extra routes live") { extraNodeIDs.allSatisfy { host.controllers[$0] != nil } && !host.transitioning }
        let extras = try extraNodeIDs.map { try XCTUnwrap(host.controllers[$0]) }
        for extra in extras {
            extra.pushed = false
            extra.projectedSource = nil
            extra.projected = nil
        }
        nav.setViewControllers([root, detail], animated: false)
        var cursor = 0
        var trigger: RouteController = detail
        var nestedPrepareRan = false
        stub.onRoute = { event, controller, _ in
            guard event == .changed, let vc = controller as? RouteController, vc === trigger, cursor < extras.count else { return }
            let next = extras[cursor]
            cursor += 1
            trigger = next
            var current = nav.stackRoutes.compactMap { $0 as? RouteController }
            current.append(next)
            nav.setViewControllers(current, animated: false)
            if !nestedPrepareRan {
                nestedPrepareRan = true
                host.prepareRoutes(current, in: nav)
            }
        }
        detail.projectedSource = nil
        detail.projected = nil
        host.prepareRoutes([root, detail], in: nav)
        stub.onRoute = nil
        let sweepState = host.prepareSweeps[ObjectIdentifier(nav)]
        XCTAssertEqual(sweepState?.totalDefers, 1, "nested authoritative prepareRoutes must only enqueue one continuation per turn")
        let sourceBeforeRetire = detail.projectedSource?.bar
        XCTAssertEqual(sourceBeforeRetire, .header)
        var hatchedAfterRetire = 0
        stub.onRoute = { event, controller, _ in
            if event == .changed, controller === detail { hatchedAfterRetire += 1 }
        }
        if host.primaryNavigation === nav { host.primaryNavigation = nil }
        host.tabStacks.removeValue(forKey: panelID)
        host.retireStack(nav)
        XCTAssertNil(host.prepareSweeps[ObjectIdentifier(nav)], "retireStack must remove prepareSweeps entry")
        waitForMainQueue()
        stub.onRoute = nil
        XCTAssertEqual(hatchedAfterRetire, 0, "retired stack continuation must not re-hatch routes")
        XCTAssertEqual(detail.projectedSource?.bar, .header,
                       "retired stack continuation must not clobber live route projectedSource")

        // 2. Ending a route inside projectBack's backButtonTitle observer skips project(...) and coverLifted.
        endCurrentSession()
        let stub2 = RouteHatchBackStub()
        let (session2, host2, nav2, detail2) = try pushNavBackDetail(in: scene, natives: stub2)
        let root2 = try XCTUnwrap(nav2.stackRoutes.first as? RouteController)
        let detailHeader = try XCTUnwrap(detail2.lifted)
        detail2.projectedSource = nil
        detail2.backHistory = BackHistory(authored: "Stale", heading: nil, head: nil, fillFromHeading: false)
        detail2.navigationItem.backButtonTitle = "Stale"
        var endedInObserver = false
        let backTitleObs = detail2.navigationItem.observe(\.backButtonTitle, options: []) { _, _ in
            guard !endedInObserver else { return }
            endedInObserver = true
            let panel = session2.presenter.views.values.first { $0.props["id"] == "panel-sessions" }
            let app = session2.presenter.views.values.first { $0.props["testId"] == "app" }
            if let panel, let app, let rootID = (host2.logicalChildren[panel.id] ?? []).first {
                session2.presenter.apply(wireBatch([
                    ["op": "children", "id": Int(panel.id), "ids": [Int(rootID)]],
                    ["op": "props", "id": Int(app.id), "set": ["navigationKey": "sessions"], "clear": []],
                ]))
            }
        }
        host2.prepareRoutes([root2, detail2], in: nav2)
        backTitleObs.invalidate()
        XCTAssertTrue(endedInObserver)
        XCTAssertTrue(detail2.ended)
        XCTAssertFalse(detailHeader.isHidden, "ended route must not have its header re-hidden by project()")
        XCTAssertNil(detail2.lifted, "ended route must not have lifted re-assigned after projectBack")
        XCTAssertNil(detail2.projectedSource, "ended route must not overwrite projectedSource after projectBack")
    }

    func testSplitIncomingNilPreservedAcrossAppearanceChangedAndLiveListRootSwapReconcilesDetail() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "split bar requires a hosted window scene") }
        let compactFrame = CGRect(x: 0, y: 0, width: 402, height: 874)
        let session = try boot("SPLIT_BACK", in: scene, frame: compactFrame, horizontal: .compact, natives: nil)
        let host = session.presenter.navigationHost
        until("compact split root") { host.split?.controller.isCollapsed == true && !host.transitioning }
        let columns = try XCTUnwrap(host.split)
        session.presenter.press(try XCTUnwrap(node("row-a")).id)
        until("book-a pushed") { columns.detailRoutes.count == 1 && columns.nested && !columns.adapting && !host.transitioning }
        let listRoot = try XCTUnwrap(columns.list.stackRoutes.first as? RouteController)
        let d1 = try XCTUnwrap(columns.detailRoutes.first)

        // 1. Calling appearanceChanged() inside a backButtonTitle observer during .incoming(nil) keeps Back title cleared.
        let outgoingBackTitle = try XCTUnwrap(listRoot.navigationItem.backButtonTitle)
        XCTAssertFalse(outgoingBackTitle.isEmpty)
        var refreshedAppearance = false
        let titleObs = listRoot.navigationItem.observe(\.backButtonTitle, options: []) { _, _ in
            guard !refreshedAppearance else { return }
            refreshedAppearance = true
            host.appearanceChanged()
        }
        host.prepareRoutes([listRoot], in: columns.list, splitDetail: .incoming(nil))
        titleObs.invalidate()
        XCTAssertTrue(refreshedAppearance)
        XCTAssertNotEqual(listRoot.navigationItem.backButtonTitle, outgoingBackTitle,
                          "nested appearanceChanged() must carry .incoming(nil) instead of restoring outgoing detail Back title")

        // 2. Swapping columns.list root from L1 to L2 (navigationSplitRestore="none") inside KVO reconciles d1 via syncSplitBack & nested prepareRoutes.
        let l2Node = NodeView(id: 920_001, kind: "view", presenter: session.presenter)
        l2Node.props["navigationKey"] = "list-root-2"
        l2Node.props["navigationSplitRestore"] = "none"
        let l2 = RouteController(l2Node)
        d1.projectedBackAction = nil
        d1.navigationItem.backAction = nil
        var swapped = false
        let swapObs = d1.navigationItem.observe(\.backAction, options: [.prior]) { _, change in
            guard change.isPrior, !swapped else { return }
            swapped = true
            columns.list.setViewControllers([l2], animated: false)
            host.prepareRoutes([d1], in: columns.detail, splitListRoot: l2)
        }
        host.syncSplitBack(columns)
        swapObs.invalidate()
        XCTAssertTrue(swapped)
        XCTAssertTrue(host.routerOwnsBack(at: 0, in: columns))
        XCTAssertEqual(d1.projectedBackAction?.active, true, "swapped list root L2 must activate Exact Back on d1")
        XCTAssertEqual(d1.navigationItem.backAction?.identifier, NavigationHost.exactBackActionID)
        _ = session
    }

    func testHostedItemCustomViewReplacementAndRootBackActionEdges() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "navigation bar requires a hosted window scene") }
        let stub = RouteHatchBackStub()
        let (_, _, nav, detail) = try pushNavBackDetail(in: scene, natives: stub)
        let root = try XCTUnwrap(nav.stackRoutes.first as? RouteController)

        // 1. Custom stock backAction on a stack root or expanded split detail root keeps .leading (UIKit shows no Back button).
        let leadHosted = HostedItemView(node: root.node, parent: root.node)
        let leadItem = UIBarButtonItem(customView: leadHosted)
        root.navigationItem.leftBarButtonItems = [leadItem]
        root.navigationItem.hidesBackButton = false
        root.navigationItem.leftItemsSupplementBackButton = true
        root.navigationItem.backAction = nil
        root.reconcileHostedBarEdges()
        XCTAssertEqual(leadHosted.edge, .leading, "root without backAction gives leading hosted item .leading edge")
        root.navigationItem.backAction = UIAction(title: "Up") { _ in }
        root.reconcileHostedBarEdges()
        XCTAssertEqual(leadHosted.edge, .leading, "UIKit shows no Back button on a root with backAction, so leading hosted item keeps .leading")
        root.pushed = true
        root.expandedSplitRoot = true
        root.reconcileHostedBarEdges()
        XCTAssertEqual(leadHosted.edge, .leading, "expanded split detail root with preserved backAction keeps .leading")
        root.pushed = false
        root.expandedSplitRoot = false

        // 2. Replacing barButtonItem.customView detaches the former HostedItemView's edge, closure, and owner.
        let oldHosted = HostedItemView(node: detail.node, parent: detail.node)
        let newHosted = HostedItemView(node: detail.node, parent: detail.node)
        let rightItem = UIBarButtonItem(customView: oldHosted)
        detail.navigationItem.rightBarButtonItems = [rightItem]
        detail.reconcileHostedBarEdges()
        XCTAssertEqual(oldHosted.edge, .trailing)
        XCTAssertTrue(oldHosted.reconcileEdgeOwner === detail)
        XCTAssertNotNil(oldHosted.reconcileEdge)
        rightItem.customView = newHosted
        detail.reconcileHostedBarEdges()
        XCTAssertNil(oldHosted.edge, "replaced HostedItemView must clear its edge")
        XCTAssertNil(oldHosted.reconcileEdge, "replaced HostedItemView must clear its reconcileEdge closure")
        XCTAssertNil(oldHosted.reconcileEdgeOwner, "replaced HostedItemView must clear its reconcileEdgeOwner")
        XCTAssertEqual(newHosted.edge, .trailing, "replacement HostedItemView must claim .trailing edge")
        XCTAssertTrue(newHosted.reconcileEdgeOwner === detail)
    }

    func testTitleObserverHeaderHideRouteEndStackRetireAndStagnantPendingCap() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "navigation bar requires a hosted window scene") }

        // 1. Hiding a trailing button from a title KVO observer must not let outer project() restore the hidden item.
        do {
            let stub = RouteHatchBackStub()
            let (session, host, nav, detail) = try pushNavBackDetail(in: scene, natives: stub)
            let root = try XCTUnwrap(nav.stackRoutes.first as? RouteController)
            let header = try XCTUnwrap(detail.node.childNodes.first { $0.props["semanticTag"] == "header" })
            let initialRightCount = detail.navigationItem.rightBarButtonItems?.count ?? 0
            let trailingID = 930_001
            var headerChildren = header.childNodes.map { Int($0.id) }
            headerChildren.append(trailingID)
            session.presenter.apply(wireBatch([
                ["op": "create", "id": trailingID, "kind": "button",
                 "props": ["accessibilityRole": "button", "title": "Share"], "handlers": ["press"]],
                ["op": "children", "id": Int(header.id), "ids": headerChildren],
            ]))
            XCTAssertEqual(detail.navigationItem.rightBarButtonItems?.count, initialRightCount + 1)
            detail.projectedSource = nil
            detail.projectedFaces = nil
            detail.navigationItem.title = "BeforeHide"
            var hidInTitle = false
            let titleObs = detail.navigationItem.observe(\.title, options: []) { _, _ in
                guard !hidInTitle else { return }
                hidInTitle = true
                session.presenter.apply(wireBatch([
                    ["op": "style", "id": trailingID, "style": ["display": "none"]],
                ]))
            }
            host.prepareRoutes([root, detail], in: nav)
            titleObs.invalidate()
            XCTAssertTrue(hidInTitle)
            XCTAssertEqual(detail.navigationItem.rightBarButtonItems?.count ?? 0, initialRightCount,
                           "outer project() must not restore a trailing item hidden inside title KVO")
            host.prepareRoutes([root, detail], in: nav)
            XCTAssertEqual(detail.navigationItem.rightBarButtonItems?.count ?? 0, initialRightCount)
            endCurrentSession()
        }

        // 2. Ending route from title KVO leaves header unhidden and lifted nil; retiring stack from title KVO skips hatch.
        do {
            let stub = RouteHatchBackStub()
            let (session, host, nav, detail) = try pushNavBackDetail(in: scene, natives: stub)
            let root = try XCTUnwrap(nav.stackRoutes.first as? RouteController)
            let header = try XCTUnwrap(detail.lifted)
            detail.projectedSource = nil
            detail.projectedFaces = nil
            detail.navigationItem.title = "BeforeEnd"
            var endedInTitle = false
            let titleObs = detail.navigationItem.observe(\.title, options: []) { _, _ in
                guard !endedInTitle else { return }
                endedInTitle = true
                let panel = session.presenter.views.values.first { $0.props["id"] == "panel-sessions" }
                let app = session.presenter.views.values.first { $0.props["testId"] == "app" }
                if let panel, let app, let rootID = (host.logicalChildren[panel.id] ?? []).first {
                    session.presenter.apply(wireBatch([
                        ["op": "children", "id": Int(panel.id), "ids": [Int(rootID)]],
                        ["op": "props", "id": Int(app.id), "set": ["navigationKey": "sessions"], "clear": []],
                    ]))
                }
            }
            host.prepareRoutes([root, detail], in: nav)
            titleObs.invalidate()
            XCTAssertTrue(endedInTitle)
            XCTAssertTrue(detail.ended)
            XCTAssertFalse(header.isHidden, "outer project() must not re-hide an ended route's header")
            XCTAssertNil(detail.lifted, "outer project() must not restore lifted on an ended route")
            endCurrentSession()
        }

        // 3. Synchronously retiring a stack from title KVO aborts active prepareRoutes with zero post-retire hatches.
        do {
            let stub = RouteHatchBackStub()
            let (session, host, nav, detail) = try pushNavBackDetail(in: scene, natives: stub)
            let root = try XCTUnwrap(nav.stackRoutes.first as? RouteController)
            var hatchedAfterRetire = 0
            var retired = false
            stub.onRoute = { event, controller, _ in
                if retired, event == .changed, controller === detail { hatchedAfterRetire += 1 }
            }
            detail.projectedSource = nil
            detail.projectedFaces = nil
            detail.navigationItem.title = "BeforeRetire"
            let titleObs = detail.navigationItem.observe(\.title, options: []) { _, _ in
                guard !retired else { return }
                retired = true
                if host.primaryNavigation === nav { host.primaryNavigation = nil }
                host.tabStacks.removeValue(forKey: host.tabPanels[1])
                host.retireStack(nav)
            }
            host.prepareRoutes([root, detail], in: nav)
            titleObs.invalidate()
            stub.onRoute = nil
            XCTAssertTrue(retired)
            XCTAssertEqual(hatchedAfterRetire, 0, "synchronously retired stack must not deliver .changed hatch")
            _ = session
            endCurrentSession()
        }

        // 4. Stagnant pending route invalidated on every sweep stops at 4 stagnant defers (not 64).
        do {
            let stub = RouteHatchBackStub()
            let (session, host, nav, detail) = try pushNavBackDetail(in: scene, natives: stub)
            let root = try XCTUnwrap(nav.stackRoutes.first as? RouteController)
            let backNode = try XCTUnwrap(node("back-detail"))
            var titleWrites = 0
            var disableNext = true
            let obs = detail.navigationItem.observe(\.title, options: []) { _, _ in
                titleWrites += 1
                if disableNext {
                    backNode.props["disabled"] = "true"
                } else {
                    backNode.props.removeValue(forKey: "disabled")
                }
                disableNext.toggle()
            }
            detail.projectedSource = nil
            detail.projectedFaces = nil
            detail.navigationItem.title = "StagnantStart"
            host.prepareRoutes([root, detail], in: nav)
            until("stagnant pending route stopped deferring") { host.prepareSweeps[ObjectIdentifier(nav)] == nil }
            obs.invalidate()
            XCTAssertGreaterThanOrEqual(titleWrites, 4)
            XCTAssertLessThan(titleWrites, 40,
                              "stagnant pending route must hit 4-defer stall cap instead of 64-turn total cap (got \(titleWrites) title writes)")
            _ = session
            endCurrentSession()
        }
    }

    func testNestedNonReplacingLiveListRootSwapPreservesAuthoritativeIncomingDetailRoutes() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "split bar requires a hosted window scene") }
        let compactFrame = CGRect(x: 0, y: 0, width: 402, height: 874)
        let stub = RouteHatchBackStub()
        let session = try boot("SPLIT_BACK", in: scene, frame: compactFrame, horizontal: .compact, natives: stub)
        let host = session.presenter.navigationHost
        until("compact split root") { host.split?.controller.isCollapsed == true && !host.transitioning }
        let columns = try XCTUnwrap(host.split)
        session.presenter.press(try XCTUnwrap(node("row-a")).id)
        until("book-a pushed") { columns.detailRoutes.count == 1 && columns.nested && !columns.adapting && !host.transitioning }
        let d1 = try XCTUnwrap(columns.detailRoutes.first)
        let l1 = try XCTUnwrap(columns.list.stackRoutes.first as? RouteController)
        session.presenter.press(try XCTUnwrap(node("notes-a")).id)
        until("notes-a pushed") { columns.detailRoutes.count == 2 && columns.nested && !columns.adapting && !host.transitioning }
        let d2 = try XCTUnwrap(columns.detailRoutes.last)
        let expectedD2Title = d2.navigationItem.title

        let l2Node = NodeView(id: 940_001, kind: "view", presenter: session.presenter)
        l2Node.props["navigationKey"] = "list-root-swap"
        l2Node.props["navigationSplitRestore"] = "none"
        let l2 = RouteController(l2Node)

        columns.detail.setViewControllers([d1], animated: false)
        d2.pushed = false
        d2.projectedSource = nil
        d2.projectedFaces = nil
        d2.projected = nil
        d2.navigationItem.title = nil

        var swapped = false
        var d2Hatched = 0
        stub.onRoute = { event, controller, _ in
            if controller === d2, event == .built || event == .changed { d2Hatched += 1 }
        }
        d1.projectedSource = nil
        d1.projectedFaces = nil
        d1.navigationItem.title = "BeforeNestedSwap"
        let obs = d1.navigationItem.observe(\.title, options: []) { _, _ in
            guard !swapped else { return }
            swapped = true
            columns.list.setViewControllers([l2], animated: false)
            // Nested non-replacing refresh sees liveListRootChanged while columns.detail still holds [d1].
            host.prepareRoutes([d1], in: columns.detail)
        }
        host.prepareRoutes([d1, d2], in: columns.detail, splitListRoot: l1, replacesRoutes: true)
        obs.invalidate()
        stub.onRoute = nil

        XCTAssertTrue(swapped)
        XCTAssertTrue(d2.pushed, "nested non-replacing liveListRootChanged must not drop incoming d2")
        XCTAssertNotNil(d2.projectedSource, "incoming d2 must still receive header projection")
        XCTAssertEqual(d2.navigationItem.title, expectedD2Title)
        XCTAssertGreaterThanOrEqual(d2Hatched, 1, "incoming d2 must still receive routeHatch")
    }

    func testTitleObserverEnablePriorHeadingRetireNativeItemAndTransparentReentry() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "navigation bar requires a hosted window scene") }

        // 1. Title KVO disabling Share via enabled-only fast path must not be overwritten by outer project().
        do {
            let stub = RouteHatchBackStub()
            let (session, host, nav, detail) = try pushNavBackDetail(in: scene, natives: stub)
            let root = try XCTUnwrap(nav.stackRoutes.first as? RouteController)
            let header = try XCTUnwrap(detail.node.childNodes.first { $0.props["semanticTag"] == "header" })
            let shareID = 950_001
            var headerChildren = header.childNodes.map { Int($0.id) }
            headerChildren.append(shareID)
            session.presenter.apply(wireBatch([
                ["op": "create", "id": shareID, "kind": "button",
                 "props": ["accessibilityRole": "button", "title": "Share"], "handlers": ["press"]],
                ["op": "children", "id": Int(header.id), "ids": headerChildren],
            ]))
            let shareItem = try XCTUnwrap(detail.barItemsMade[UInt32(shareID)]?.bar)
            XCTAssertTrue(shareItem.isEnabled)
            detail.projectedSource = nil
            detail.projectedFaces = nil
            detail.navigationItem.title = "BeforeDisableShare"
            var disabledInTitle = false
            let obs = detail.navigationItem.observe(\.title, options: []) { _, _ in
                guard !disabledInTitle else { return }
                disabledInTitle = true
                session.presenter.apply(wireBatch([
                    ["op": "props", "id": shareID, "set": ["disabled": "true"], "clear": []],
                ]))
            }
            host.prepareRoutes([root, detail], in: nav)
            obs.invalidate()
            XCTAssertTrue(disabledInTitle)
            XCTAssertFalse(shareItem.isEnabled, "outer project() must not re-enable Share disabled in title KVO")
            host.appearanceChanged()
            XCTAssertFalse(shareItem.isEnabled, "subsequent appearance refresh must keep Share disabled")
            endCurrentSession()
        }

        // 2. Title observer retiring stack and installing native trailing item keeps that native item intact.
        do {
            let stub = RouteHatchBackStub()
            let (session, host, nav, detail) = try pushNavBackDetail(in: scene, natives: stub)
            let root = try XCTUnwrap(nav.stackRoutes.first as? RouteController)
            let nativeItem = UIBarButtonItem(title: "NativeOnly", style: .plain, target: nil, action: nil)
            detail.projectedSource = nil
            detail.projectedFaces = nil
            detail.navigationItem.title = "BeforeNativeRetire"
            var retiredAndReplaced = false
            let obs = detail.navigationItem.observe(\.title, options: []) { _, _ in
                guard !retiredAndReplaced else { return }
                retiredAndReplaced = true
                if host.primaryNavigation === nav { host.primaryNavigation = nil }
                host.tabStacks.removeValue(forKey: host.tabPanels[1])
                host.retireStack(nav)
                detail.navigationItem.rightBarButtonItems = [nativeItem]
            }
            host.prepareRoutes([root, detail], in: nav)
            obs.invalidate()
            XCTAssertTrue(retiredAndReplaced)
            XCTAssertEqual(detail.navigationItem.rightBarButtonItems?.count, 1)
            XCTAssertTrue(detail.navigationItem.rightBarButtonItems?.first === nativeItem,
                          "outer project() must abort after stack retirement instead of overwriting native bar items")
            _ = session
            endCurrentSession()
        }

        // 4. Title observer flipping navigationBar="transparent" must not let outer prepareRoutes overwrite scrollEdgeAppearance.
        do {
            let stub = RouteHatchBackStub()
            let (session, host, nav, detail) = try pushNavBackDetail(in: scene, natives: stub)
            let root = try XCTUnwrap(nav.stackRoutes.first as? RouteController)
            detail.projectedSource = nil
            detail.projectedFaces = nil
            detail.navigationItem.title = "BeforeTransparent"
            var flippedTransparent = false
            let obs = detail.navigationItem.observe(\.title, options: []) { _, _ in
                guard !flippedTransparent else { return }
                flippedTransparent = true
                session.presenter.apply(wireBatch([
                    ["op": "props", "id": Int(detail.node.id), "set": ["navigationBar": "transparent"], "clear": []],
                ]))
            }
            host.prepareRoutes([root, detail], in: nav)
            obs.invalidate()
            XCTAssertTrue(flippedTransparent)
            XCTAssertNotNil(detail.navigationItem.scrollEdgeAppearance,
                            "outer prepareRoutes must not overwrite scrollEdgeAppearance set by nested transparent projection")
            endCurrentSession()
        }
    }

    func testBackActionSyncReplayAndSplitBackStopWhenStackRetires() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "navigation bar requires a hosted window scene") }

        // 1. Exact clear triggers did-change observer that requests reactivation and retires nav: synchronous replay must skip.
        do {
            let stub = RouteHatchBackStub()
            let (session, host, nav, detail) = try pushNavBackDetail(in: scene, natives: stub)
            XCTAssertEqual(detail.navigationItem.backAction?.identifier, NavigationHost.exactBackActionID)
            var ranInClear = false
            let obs = detail.navigationItem.observe(\.backAction, options: []) { _, _ in
                guard !ranInClear else { return }
                ranInClear = true
                _ = host.projectBackAction(detail, canGoBack: true, ownsBack: true)
                if host.primaryNavigation === nav { host.primaryNavigation = nil }
                host.tabStacks.removeValue(forKey: host.tabPanels[1])
                host.retireStack(nav)
            }
            _ = host.projectBackAction(detail, canGoBack: false, ownsBack: false)
            obs.invalidate()
            XCTAssertTrue(ranInClear)
            XCTAssertNil(detail.navigationItem.backAction,
                         "synchronous pending replay must not reinstall Exact backAction on a retired stack")
            _ = session
            endCurrentSession()
        }

        // 2. Retiring columns.detail inside backAction observer during syncSplitBack must not emit .changed after retirement.
        do {
            let stub = RouteHatchBackStub()
            let session = try boot("SPLIT_BACK", in: scene, frame: CGRect(x: 0, y: 0, width: 393, height: 852), horizontal: .compact, natives: stub)
            let host = session.presenter.navigationHost
            until("compact split root") { host.split?.controller.isCollapsed == true && !host.transitioning }
            let columns = try XCTUnwrap(host.split)
            session.presenter.press(try XCTUnwrap(node("row-a")).id)
            until("split detail a pushed") {
                columns.detailRoutes.count == 1 && columns.nested && !columns.adapting && !host.transitioning
            }
            let detail = try XCTUnwrap(columns.detailRoutes.first)
            // Expand split so syncSplitBack clears Exact's backAction on detail.
            let win = try XCTUnwrap(window)
            win.traitOverrides.horizontalSizeClass = .regular
            win.frame = CGRect(x: 0, y: 0, width: 1024, height: 768)
            win.layoutIfNeeded()
            until("split expanded") { !columns.settledCollapsed && !host.transitioning }
            // Re-install Exact backAction so syncSplitBack performs a real clear and fires KVO.
            _ = host.projectBackAction(detail, canGoBack: true, ownsBack: true)
            var retiredInBackObs = false
            var hatchedAfterRetire = 0
            stub.onRoute = { event, controller, _ in
                if controller === detail, event == .changed, retiredInBackObs { hatchedAfterRetire += 1 }
            }
            let obs = detail.navigationItem.observe(\.backAction, options: []) { _, _ in
                guard !retiredInBackObs else { return }
                retiredInBackObs = true
                host.retireStack(columns.detail)
            }
            host.syncSplitBack(columns)
            obs.invalidate()
            stub.onRoute = nil
            XCTAssertTrue(retiredInBackObs)
            XCTAssertEqual(hatchedAfterRetire, 0,
                           "syncSplitBack must not deliver .changed after columns.detail was retired")
            endCurrentSession()
        }
    }

    func testNestedEnableLargeTitleHatchTitlePriorSettersAndTitleViewReentry() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "navigation bar requires a hosted window scene") }

        // 1. Heading 2 -> 1 while title observer disables Share and calls appearanceChanged() must not leave largeTitleDisplayMode == .never.
        do {
            let stub = RouteHatchBackStub()
            let (session, host, nav, detail) = try pushNavBackDetail(in: scene, natives: stub)
            let root = try XCTUnwrap(nav.stackRoutes.first as? RouteController)
            let header = try XCTUnwrap(detail.node.childNodes.first { $0.props["semanticTag"] == "header" })
            let heading = try XCTUnwrap(header.childNodes.first { $0.isHeading })
            let shareID = 960_001
            var headerChildren = header.childNodes.map { Int($0.id) }
            headerChildren.append(shareID)
            session.presenter.apply(wireBatch([
                ["op": "create", "id": shareID, "kind": "button",
                 "props": ["accessibilityRole": "button", "title": "Share"], "handlers": ["press"]],
                ["op": "children", "id": Int(header.id), "ids": headerChildren],
                ["op": "props", "id": Int(heading.id), "set": ["accessibilityHeadingLevel": "2"], "clear": []],
            ]))
            XCTAssertEqual(detail.navigationItem.largeTitleDisplayMode, .never)
            var ranInTitle = false
            let obs = detail.navigationItem.observe(\.title, options: []) { _, _ in
                guard !ranInTitle else { return }
                ranInTitle = true
                session.presenter.apply(wireBatch([
                    ["op": "props", "id": shareID, "set": ["disabled": "true"], "clear": []],
                ]))
                host.appearanceChanged()
            }
            session.presenter.apply(wireBatch([
                ["op": "props", "id": Int(heading.id), "set": ["accessibilityHeadingLevel": "1", "text": "LargeNow"], "clear": []],
            ]))
            obs.invalidate()
            XCTAssertTrue(ranInTitle)
            XCTAssertEqual(detail.projectedSource?.level, 1)
            XCTAssertEqual(detail.navigationItem.largeTitleDisplayMode, .always,
                           "unfinished outer projection must not publish cached faces that let nested enable skip largeTitleDisplayMode")
            host.appearanceChanged()
            XCTAssertEqual(detail.navigationItem.largeTitleDisplayMode, .always)
            _ = root
            endCurrentSession()
        }

        // 2. Plain post-set title observer preserves routeHatch's custom title.
        do {
            let stub = RouteHatchBackStub()
            let (session, host, nav, detail) = try pushNavBackDetail(in: scene, natives: stub)
            let root = try XCTUnwrap(nav.stackRoutes.first as? RouteController)
            let header = try XCTUnwrap(detail.node.childNodes.first { $0.props["semanticTag"] == "header" })
            let shareID = 960_002
            var headerChildren = header.childNodes.map { Int($0.id) }
            headerChildren.append(shareID)
            session.presenter.apply(wireBatch([
                ["op": "create", "id": shareID, "kind": "button",
                 "props": ["accessibilityRole": "button", "title": "Share"], "handlers": ["press"]],
                ["op": "children", "id": Int(header.id), "ids": headerChildren],
            ]))
            let expectedTitle = "CustomByHatch"
            stub.onRoute = { event, controller, _ in
                if controller === detail, event == .changed {
                    detail.navigationItem.title = expectedTitle
                }
            }
            detail.projectedSource = nil
            detail.projectedFaces = nil
            detail.navigationItem.title = "BeforeTitleTest"
            var triggered = false
            let obs = detail.navigationItem.observe(\.title, options: []) { _, _ in
                guard !triggered else { return }
                triggered = true
                session.presenter.apply(wireBatch([
                    ["op": "props", "id": shareID, "set": ["disabled": "true"], "clear": []],
                ]))
            }
            host.prepareRoutes([root, detail], in: nav)
            obs.invalidate()
            stub.onRoute = nil
            XCTAssertTrue(triggered)
            XCTAssertEqual(detail.navigationItem.title, expectedTitle,
                           "outer project must preserve routeHatch title override")
            endCurrentSession()
        }

        // 3. Enabled-only fast path guards: multi-item plain KVO and stack retirement.
        do {
            let stub = RouteHatchBackStub()
            let (session, host, nav, detail) = try pushNavBackDetail(in: scene, natives: stub)
            let header = try XCTUnwrap(detail.node.childNodes.first { $0.props["semanticTag"] == "header" })
            let btnA = 960_010, btnB = 960_011
            var headerChildren = header.childNodes.map { Int($0.id) }
            headerChildren.append(contentsOf: [btnA, btnB])
            session.presenter.apply(wireBatch([
                ["op": "create", "id": btnA, "kind": "button",
                 "props": ["accessibilityRole": "button", "title": "BtnA"], "handlers": ["press"]],
                ["op": "create", "id": btnB, "kind": "button",
                 "props": ["accessibilityRole": "button", "title": "BtnB"], "handlers": ["press"]],
                ["op": "children", "id": Int(header.id), "ids": headerChildren],
            ]))
            let itemA = try XCTUnwrap(detail.barItemsMade[UInt32(btnA)]?.bar)
            let itemB = try XCTUnwrap(detail.barItemsMade[UInt32(btnB)]?.bar)
            // Case A: plain KVO on itemA re-enables btnB while outer enable disables [btnA, btnB].
            var ranA = false
            let obsA = itemA.observe(\.isEnabled, options: []) { _, _ in
                guard !ranA else { return }
                ranA = true
                session.presenter.apply(wireBatch([
                    ["op": "props", "id": btnB, "set": [:], "clear": ["disabled"]],
                ]))
            }
            session.presenter.apply(wireBatch([
                ["op": "props", "id": btnA, "set": ["disabled": "true"], "clear": []],
                ["op": "props", "id": btnB, "set": ["disabled": "true"], "clear": []],
            ]))
            obsA.invalidate()
            XCTAssertTrue(ranA)
            XCTAssertTrue(itemB.isEnabled, "outer enable() must abort after nested re-entry instead of disabling itemB")
            XCTAssertFalse(itemB.accessibilityTraits.contains(.notEnabled))
            XCTAssertEqual(detail.barItemsMade[UInt32(btnB)]?.item.disabled, false)

            // Case B: stack retirement inside itemA KVO must prevent outer enable from mutating itemB.
            var retiredInEnable = false
            let obsRetire = itemA.observe(\.isEnabled, options: []) { _, _ in
                guard !retiredInEnable else { return }
                retiredInEnable = true
                if host.primaryNavigation === nav { host.primaryNavigation = nil }
                host.tabStacks.removeValue(forKey: host.tabPanels[1])
                host.retireStack(nav)
                itemB.isEnabled = true
            }
            session.presenter.apply(wireBatch([
                ["op": "props", "id": btnA, "set": [:], "clear": ["disabled"]],
                ["op": "props", "id": btnB, "set": ["disabled": "true"], "clear": []],
            ]))
            obsRetire.invalidate()
            XCTAssertTrue(retiredInEnable)
            XCTAssertTrue(itemB.isEnabled, "outer enable() must stop touching items after stack retirement")
            endCurrentSession()
        }

        // 4. titleView observer flipping navigationBar="transparent" during segmentedTitle must keep scrollEdgeAppearance.
        do {
            let stub = RouteHatchBackStub()
            let (session, host, nav, detail) = try pushNavBackDetail(in: scene, natives: stub)
            let header = try XCTUnwrap(detail.node.childNodes.first { $0.props["semanticTag"] == "header" })
            let tablistID = 960_020, tab1ID = 960_021, tab2ID = 960_022
            var children = header.childNodes.map { Int($0.id) }
            children.append(tablistID)
            var flippedOnTitleView = false
            let obsTitleView = detail.navigationItem.observe(\.titleView, options: []) { _, _ in
                guard !flippedOnTitleView else { return }
                flippedOnTitleView = true
                session.presenter.apply(wireBatch([
                    ["op": "props", "id": Int(detail.node.id), "set": ["navigationBar": "transparent"], "clear": []],
                ]))
            }
            session.presenter.apply(wireBatch([
                ["op": "create", "id": tablistID, "kind": "view", "props": ["accessibilityRole": "tablist"]],
                ["op": "create", "id": tab1ID, "kind": "button", "props": ["accessibilityRole": "tab", "title": "All", "accessibilitySelected": "true"], "handlers": ["press"]],
                ["op": "create", "id": tab2ID, "kind": "button", "props": ["accessibilityRole": "tab", "title": "Open"], "handlers": ["press"]],
                ["op": "children", "id": tablistID, "ids": [tab1ID, tab2ID]],
                ["op": "children", "id": Int(header.id), "ids": children],
            ]))
            obsTitleView.invalidate()
            XCTAssertTrue(flippedOnTitleView)
            XCTAssertNotNil(detail.navigationItem.scrollEdgeAppearance,
                            "outer prepareRoutes must not wipe scrollEdgeAppearance set during titleView KVO")
            _ = (host, nav)
            endCurrentSession()
        }
    }

    func testSameSourceKVOReentryDefersHatchUntilOuterProjectionCommits() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "navigation bar requires a hosted window scene") }
        // 1. Plain & .prior same-source title KVO calling appearanceChanged() must wait for outer project() before hatching.
        for usePrior in [false, true] {
            let stub = RouteHatchBackStub()
            let (session, host, _, detail) = try pushNavBackDetail(in: scene, natives: stub)
            let header = try XCTUnwrap(detail.node.childNodes.first { $0.props["semanticTag"] == "header" })
            let heading = try XCTUnwrap(header.childNodes.first { $0.isHeading })
            session.presenter.apply(wireBatch([["op": "props", "id": Int(heading.id), "set": ["accessibilityHeadingLevel": "2", "text": "OldHeading"], "clear": []]]))
            let hatchItem = UIBarButtonItem(title: "HatchItem", style: .plain, target: nil, action: nil)
            var hatchCalls = 0, seenTitles: [String?] = [], ranInTitle = false
            stub.onRoute = { event, controller, _ in
                guard controller === detail, event == .changed else { return }
                hatchCalls += 1; seenTitles.append(detail.navigationItem.title)
                if usePrior { detail.navigationItem.title = "AppTitle" }
                else { detail.navigationItem.largeTitleDisplayMode = .never; detail.navigationItem.rightBarButtonItems = [hatchItem] }
            }
            let obs = detail.navigationItem.observe(\.title, options: usePrior ? [.prior] : []) { _, change in
                if usePrior && !change.isPrior { return }
                guard !ranInTitle else { return }
                ranInTitle = true; host.appearanceChanged()
            }
            session.presenter.apply(wireBatch([["op": "props", "id": Int(heading.id), "set": ["accessibilityHeadingLevel": "1", "text": "NewHeading"], "clear": []]]))
            obs.invalidate(); stub.onRoute = nil
            XCTAssertTrue(ranInTitle)
            XCTAssertEqual(hatchCalls, 1, "usePrior=\(usePrior): same-source KVO refresh must hatch once after outer project commits")
            XCTAssertEqual(seenTitles, ["NewHeading"])
            if usePrior { XCTAssertEqual(detail.navigationItem.title, "AppTitle") }
            else {
                XCTAssertEqual(detail.navigationItem.largeTitleDisplayMode, .never)
                XCTAssertTrue(detail.navigationItem.rightBarButtonItems?.count == 1 && detail.navigationItem.rightBarButtonItems?.first === hatchItem)
            }
            endCurrentSession()
        }
        // 2. Plain same-source isEnabled KVO during enable() fast path must not clobber hatch override on itemB.
        do {
            let stub = RouteHatchBackStub()
            let (session, host, _, detail) = try pushNavBackDetail(in: scene, natives: stub)
            let header = try XCTUnwrap(detail.node.childNodes.first { $0.props["semanticTag"] == "header" })
            let btnA = 970_001, btnB = 970_002
            session.presenter.apply(wireBatch([
                ["op": "create", "id": btnA, "kind": "button", "props": ["accessibilityRole": "button", "title": "A"], "handlers": ["press"]],
                ["op": "create", "id": btnB, "kind": "button", "props": ["accessibilityRole": "button", "title": "B"], "handlers": ["press"]],
                ["op": "children", "id": Int(header.id), "ids": header.childNodes.map { Int($0.id) } + [btnA, btnB]],
            ]))
            let itemA = try XCTUnwrap(detail.barItemsMade[UInt32(btnA)]?.bar), itemB = try XCTUnwrap(detail.barItemsMade[UInt32(btnB)]?.bar)
            var hatchCalls = 0, ranA = false
            stub.onRoute = { event, controller, _ in
                guard controller === detail, event == .changed else { return }
                hatchCalls += 1; itemB.isEnabled = true
            }
            let obs = itemA.observe(\.isEnabled, options: []) { _, _ in
                guard !ranA else { return }
                ranA = true; host.appearanceChanged()
            }
            session.presenter.apply(wireBatch([
                ["op": "props", "id": btnA, "set": ["disabled": "true"], "clear": []],
                ["op": "props", "id": btnB, "set": ["disabled": "true"], "clear": []],
            ]))
            obs.invalidate(); stub.onRoute = nil
            XCTAssertTrue(ranA); XCTAssertEqual(hatchCalls, 1)
            XCTAssertFalse(itemA.isEnabled); XCTAssertTrue(itemB.isEnabled)
            endCurrentSession()
        }
    }

    func testFullProjectionKeptItemPriorReenableWritePriorPostSetAndSearchRetire() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "navigation bar requires a hosted window scene") }

        // 1. Full projection (heading + button disable) with .prior isEnabled observer re-enabling kept button.
        do {
            let stub = RouteHatchBackStub()
            let (session, host, _, detail) = try pushNavBackDetail(in: scene, natives: stub)
            let header = try XCTUnwrap(detail.node.childNodes.first { $0.props["semanticTag"] == "header" })
            let heading = try XCTUnwrap(header.childNodes.first { $0.isHeading })
            let btnID = 970_010
            var children = header.childNodes.map { Int($0.id) }
            children.append(btnID)
            session.presenter.apply(wireBatch([
                ["op": "create", "id": btnID, "kind": "button", "props": ["accessibilityRole": "button", "title": "Act"], "handlers": ["press"]],
                ["op": "children", "id": Int(header.id), "ids": children],
            ]))
            let item = try XCTUnwrap(detail.barItemsMade[UInt32(btnID)]?.bar)
            var reenabledInPrior = false
            let obs = item.observe(\.isEnabled, options: [.prior]) { _, change in
                guard change.isPrior, !reenabledInPrior else { return }
                reenabledInPrior = true
                session.presenter.apply(wireBatch([
                    ["op": "props", "id": btnID, "set": [:], "clear": ["disabled"]],
                ]))
            }
            session.presenter.apply(wireBatch([
                ["op": "props", "id": Int(heading.id), "set": ["text": "FullProjHeading"], "clear": []],
                ["op": "props", "id": btnID, "set": ["disabled": "true"], "clear": []],
            ]))
            obs.invalidate()
            XCTAssertTrue(reenabledInPrior)
            XCTAssertTrue(item.isEnabled, "kept item re-enabled in .prior during full project() must stay enabled")
            XCTAssertFalse(item.accessibilityTraits.contains(.notEnabled))
            host.appearanceChanged()
            XCTAssertTrue(item.isEnabled)
            XCTAssertFalse(item.accessibilityTraits.contains(.notEnabled))
            endCurrentSession()
        }

        // 2. .prior observer changes authored heading to NestedHeading; deferring until outer OuterHeading
        //    setter (and its post-set callback) unwinds lets sweep 2 project NestedHeading cleanly.
        do {
            let stub = RouteHatchBackStub()
            let (session, host, nav, detail) = try pushNavBackDetail(in: scene, natives: stub)
            let root = try XCTUnwrap(nav.stackRoutes.first as? RouteController)
            let header = try XCTUnwrap(detail.node.childNodes.first { $0.props["semanticTag"] == "header" })
            let heading = try XCTUnwrap(header.childNodes.first { $0.isHeading })
            session.presenter.apply(wireBatch([
                ["op": "props", "id": Int(heading.id), "set": ["text": "OuterHeading"], "clear": []],
            ]))
            detail.projectedSource = nil
            detail.projectedFaces = nil
            detail.navigationItem.title = "StartHeading"
            var obsDepth = 0
            var ranPrior = false
            var ranPost = false
            let obs = detail.navigationItem.observe(\.title, options: [.prior]) { _, change in
                if change.isPrior {
                    obsDepth += 1
                    guard obsDepth == 1, !ranPrior else { return }
                    ranPrior = true
                    session.presenter.apply(wireBatch([
                        ["op": "props", "id": Int(heading.id), "set": ["text": "NestedHeading"], "clear": []],
                    ]))
                } else {
                    obsDepth -= 1
                    guard obsDepth == 0, ranPrior, !ranPost else { return }
                    ranPost = true
                    detail.navigationItem.title = "Temporary"
                    detail.navigationItem.title = "OuterHeading"
                }
            }
            host.prepareRoutes([root, detail], in: nav)
            obs.invalidate()
            XCTAssertTrue(ranPrior && ranPost)
            XCTAssertEqual(detail.navigationItem.title, "NestedHeading")
            endCurrentSession()
        }

        // 3. searchController observer retiring stack and setting native titleView must block segmentedTitle.
        do {
            let stub = RouteHatchBackStub()
            let (session, host, nav, detail) = try pushNavBackDetail(in: scene, natives: stub)
            let header = try XCTUnwrap(detail.node.childNodes.first { $0.props["semanticTag"] == "header" })
            let searchID = 970_020, tablistID = 970_021, tab1ID = 970_022, tab2ID = 970_023
            var children = header.childNodes.map { Int($0.id) }
            children.append(contentsOf: [searchID, tablistID])
            let nativeTitle = UILabel()
            nativeTitle.text = "NativeTitleView"
            var retiredInSearch = false
            let obs = detail.navigationItem.observe(\.searchController, options: []) { _, _ in
                guard !retiredInSearch else { return }
                retiredInSearch = true
                if host.primaryNavigation === nav { host.primaryNavigation = nil }
                host.tabStacks.removeValue(forKey: host.tabPanels[1])
                host.retireStack(nav)
                detail.navigationItem.titleView = nativeTitle
            }
            session.presenter.apply(wireBatch([
                ["op": "create", "id": searchID, "kind": "input", "props": ["type": "search", "placeholder": "Find"]],
                ["op": "create", "id": tablistID, "kind": "view", "props": ["accessibilityRole": "tablist"]],
                ["op": "create", "id": tab1ID, "kind": "button", "props": ["accessibilityRole": "tab", "title": "All", "accessibilitySelected": "true"], "handlers": ["press"]],
                ["op": "create", "id": tab2ID, "kind": "button", "props": ["accessibilityRole": "tab", "title": "Open"], "handlers": ["press"]],
                ["op": "children", "id": tablistID, "ids": [tab1ID, tab2ID]],
                ["op": "children", "id": Int(header.id), "ids": children],
            ]))
            obs.invalidate()
            XCTAssertTrue(retiredInSearch)
            XCTAssertTrue(detail.navigationItem.titleView === nativeTitle,
                          "segmentedTitle must not replace native titleView after searchController observer retired stack")
            endCurrentSession()
        }
    }

    func testOrdinaryAndHatchedRoutesAttachZeroNavigationItemKVO() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "navigation bar requires a hosted window scene") }
        let stub = RouteHatchBackStub()
        stub.hatchesConnected = false
        let (session, host, nav, detail) = try pushNavBackDetail(in: scene, natives: stub)
        let root = try XCTUnwrap(nav.stackRoutes.first as? RouteController)
        XCTAssertNil(root.navigationItem.observationInfo, "ordinary non-hatched root must attach zero navigationItem KVO")
        XCTAssertNil(detail.navigationItem.observationInfo, "ordinary non-hatched detail must attach zero navigationItem KVO")
        XCTAssertEqual(detail.navigationItem.backAction?.identifier, NavigationHost.exactBackActionID)
        let header = try XCTUnwrap(detail.node.childNodes.first { $0.props["semanticTag"] == "header" })
        let heading = try XCTUnwrap(header.childNodes.first { $0.isHeading })
        session.presenter.apply(wireBatch([
            ["op": "props", "id": Int(heading.id), "set": ["text": "PlainRouteUpdated"], "clear": []],
        ]))
        host.prepareRoutes([root, detail], in: nav)
        XCTAssertEqual(detail.navigationItem.title, "PlainRouteUpdated")
        XCTAssertNil(detail.navigationItem.observationInfo, "ordinary route projection must never attach KVO")
        // Connecting hatches and running routeHatch must still attach zero UINavigationItem KVO.
        var hatchCalls = 0
        stub.onRoute = { _, controller, _ in
            if controller === detail { hatchCalls += 1 }
        }
        stub.hatchesConnected = true
        host.prepareRoutes([root, detail], in: nav)
        XCTAssertGreaterThan(hatchCalls, 0)
        XCTAssertNil(root.navigationItem.observationInfo, "hatched root must attach zero navigationItem KVO")
        XCTAssertNil(detail.navigationItem.observationInfo, "hatched detail must attach zero navigationItem KVO")
        endCurrentSession()
    }

    func testFiniteMultiStepPrepareChainOnSameRoutesConvergesPastFourDefers() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "navigation bar requires a hosted window scene") }
        let stub = RouteHatchBackStub()
        let (_, host, nav, detail) = try pushNavBackDetail(in: scene, natives: stub)
        let root = try XCTUnwrap(nav.stackRoutes.first as? RouteController)
        let header = try XCTUnwrap(detail.node.childNodes.first { $0.props["semanticTag"] == "header" })
        let heading = try XCTUnwrap(header.childNodes.first { $0.isHeading })
        // Drive 25 sequential authored heading updates by mutating `heading.props["text"]` during
        // `prepareRoutes` (forcing `postSource != source`, which clears `projectedSource` and queues
        // real `finishPrepareSweeps` deferrals at 4 synchronous sweeps per turn -> >= 6 deferred turns).
        var step = 0
        let targetSteps = 25
        var maxDefers = 0
        let obs = detail.navigationItem.observe(\.title, options: [.new]) { item, _ in
            guard step < targetSteps, item.title == "Step \(step)" else { return }
            maxDefers = max(maxDefers, host.prepareSweeps[ObjectIdentifier(nav)]?.totalDefers ?? 0)
            step += 1
            heading.props["text"] = "Step \(step)"
        }
        heading.props["text"] = "Step 0"
        host.prepareRoutes([root, detail], in: nav)
        until("finite 25-step chain on same RouteController converged past 4 deferrals") {
            step == targetSteps && detail.navigationItem.title == "Step \(targetSteps)"
                && detail.projectedSource?.title == "Step \(targetSteps)"
                && host.prepareSweeps[ObjectIdentifier(nav)] == nil
        }
        obs.invalidate()
        XCTAssertGreaterThanOrEqual(maxDefers, 5,
                                    "regression must exercise finishPrepareSweeps past the old stagnantDefers == 4 cap (saw \(maxDefers))")
        XCTAssertEqual(step, targetSteps)
        XCTAssertEqual(detail.navigationItem.title, "Step \(targetSteps)")
        XCTAssertEqual(detail.projectedSource?.title, "Step \(targetSteps)")
        endCurrentSession()
    }
}
#endif
