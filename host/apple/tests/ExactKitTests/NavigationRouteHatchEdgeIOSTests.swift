#if os(iOS)
import UIKit
import XCTest
@testable import ExactKit
@testable import ExactNavigation
@testable import ExactGroupedLists

/// Focused regression tests for stock `UINavigationItem` collapsed-split default Back,
/// `syncSplitBack` KVO re-entrancy, cold header font reapplication, `HostedItemView.edge`
/// visibility/next-turn alignment, `HeaderRule.walked` cost, route liveness, and inactive tab splits.
final class NavigationRouteHatchEdgeIOSTests: XCTestCase {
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

    private func resizeSplitWindow(_ window: UIWindow, frame: CGRect, horizontal: UIUserInterfaceSizeClass) {
        window.frame = frame
        window.rootViewController?.view.subviews.first?.frame = window.bounds
        window.traitOverrides.horizontalSizeClass = horizontal
        window.layoutIfNeeded()
    }

    private func pushNavBackDetail(in scene: UIWindowScene, natives: RouteHatchBackStub) throws -> (ExactSession, NavigationHost, UINavigationController, RouteController) {
        let session = try boot("NAV_BACK_GUARD", in: scene, frame: CGRect(x: 0, y: 0, width: 393, height: 852), natives: natives)
        let host = session.presenter.navigationHost
        let tabs = try XCTUnwrap(host.tabController)
        session.presenter.press(try XCTUnwrap(node("tab-sessions")).id)
        until("sessions tab selected") { tabs.selectedIndex == 1 && host.primaryNavigation != nil }
        let nav = try XCTUnwrap(tabs.selectedViewController as? UINavigationController)
        session.presenter.press(try XCTUnwrap(node("open-detail")).id)
        until("detail pushed") {
            nav.viewControllers.count == 2 && nav.transitionCoordinator == nil && !host.transitioning
                && (nav.topViewController as? RouteController) != nil
        }
        let detail = try XCTUnwrap(nav.topViewController as? RouteController)
        return (session, host, nav, detail)
    }

    func testHidesBackOverflowDefersContradictoryHatch() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "navigation bar requires a hosted window scene") }
        let stub = RouteHatchBackStub()
        let (session, _, _, detail) = try pushNavBackDetail(in: scene, natives: stub)
        let testWindow = try XCTUnwrap(window)
        let backNode = try XCTUnwrap(node("back-detail"))
        var flips = 0
        var observedPairs: [(canGoBack: Bool, hidesBack: Bool)] = []
        let hidesObserver = detail.navigationItem.observe(\.hidesBackButton, options: [.prior]) { _, change in
            guard change.isPrior, flips < 8 else { return }
            flips += 1
            let disable = flips.isMultiple(of: 2)
            session.presenter.apply(wireBatch([
                ["op": "props", "id": Int(backNode.id), "set": disable ? ["disabled": "true"] : [:], "clear": disable ? [] : ["disabled"]],
            ]))
            testWindow.overrideUserInterfaceStyle = disable ? .dark : .light
            testWindow.updateTraitsIfNeeded()
        }
        stub.onRoute = { event, controller, _ in
            guard event == .changed, let vc = controller as? RouteController, vc === detail else { return }
            observedPairs.append((vc.projectedSource?.canGoBack ?? false, vc.navigationItem.hidesBackButton))
        }
        session.presenter.press(try XCTUnwrap(node("detail-toggle-disabled")).id)
        until("deferred overflow prepare settled with hidden back") {
            flips == 8 && detail.navigationItem.hidesBackButton && detail.projectedSource?.canGoBack == false && !observedPairs.isEmpty
        }
        hidesObserver.invalidate()
        for pair in observedPairs {
            XCTAssertEqual(pair.hidesBack, !pair.canGoBack,
                           "hatch must never observe contradictory canGoBack=\(pair.canGoBack) with hidesBackButton=\(pair.hidesBack)")
        }
    }

    func testRouteHatchAndPostHatchChangesReconcileLeadingHostedEdge() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "navigation bar requires a hosted window scene") }
        let stub = RouteHatchBackStub()
        let (session, host, nav, detail) = try pushNavBackDetail(in: scene, natives: stub)
        let detailHeader = try XCTUnwrap(HeaderShape.bar(of: detail.node)?.header)
        let existingKids = (host.logicalChildren[detailHeader.id] ?? detailHeader.authoredChildNodes.map(\.id)).map(Int.init)
        session.presenter.apply(wireBatch([
            ["op": "create", "id": 9491, "kind": "view", "props": ["accessibilityRole": "status", "testId": "leading-readout"], "style": ["width": 60, "height": 22]],
            ["op": "create", "id": 9492, "kind": "text", "props": ["text": "OK"]],
            ["op": "children", "id": 9491, "ids": [9492]],
            ["op": "children", "id": Int(detailHeader.id), "ids": [9491] + existingKids],
        ]))
        session.presenter.apply(wireBatch([["op": "frame", "id": 9491, "x": 0.0, "y": 0.0, "w": 60.0, "h": 22.0]]))
        until("leading hosted status readout installed") {
            (detail.navigationItem.leftBarButtonItems?.first?.customView as? HostedItemView) != nil
        }
        let hosted = try XCTUnwrap(detail.navigationItem.leftBarButtonItems?.first?.customView as? HostedItemView)
        XCTAssertNil(hosted.edge, "leading hosted readout has no edge while Back is visible")

        var wantHidden = true
        var wantSupplement = true
        var hatchCount = 0
        stub.onRoute = { event, controller, _ in
            guard event == .changed, let vc = controller as? RouteController, vc === detail else { return }
            hatchCount += 1
            vc.navigationItem.hidesBackButton = wantHidden
            vc.navigationItem.leftItemsSupplementBackButton = wantSupplement
        }
        session.presenter.apply(wireBatch([["op": "props", "id": Int(detail.node.id), "set": ["dataset": "{\"edge\":1}"], "clear": []]]))
        until("first edge hatch ran") { hatchCount == 1 }
        XCTAssertEqual(hosted.edge, .leading)
        host.prepareRoutes(nav.stackRoutes.compactMap { $0 as? RouteController }, in: nav)
        XCTAssertEqual(hosted.edge, .leading)

        wantHidden = false
        wantSupplement = false
        session.presenter.apply(wireBatch([["op": "props", "id": Int(detail.node.id), "set": ["dataset": "{\"edge\":2}"], "clear": []]]))
        until("second edge hatch ran") { hatchCount == 2 }
        XCTAssertEqual(hosted.edge, .leading, "leftItemsSupplementBackButton=false replaces Back so leading readout sits at .leading")

        wantSupplement = true
        session.presenter.apply(wireBatch([["op": "props", "id": Int(detail.node.id), "set": ["dataset": "{\"edge\":3}"], "clear": []]]))
        until("third edge hatch ran") { hatchCount == 3 }
        XCTAssertNil(hosted.edge)

        // Post-hatch changes on the next main turn must update HostedItemView.edge via ordinary bar/window layout
        // across both KVO and non-KVO UIKit setters (`setHidesBackButton(_:animated:)`, `setLeftBarButtonItems`,
        // `rightBarButtonItem`, and `UIBarButtonItem.isHidden`).
        detail.navigationItem.setHidesBackButton(true, animated: false)
        nav.navigationBar.setNeedsLayout()
        nav.navigationBar.layoutIfNeeded()
        XCTAssertEqual(hosted.edge, .leading, "setHidesBackButton(true, animated: false) must align leading readout")
        detail.navigationItem.setHidesBackButton(false, animated: false)
        nav.navigationBar.setNeedsLayout()
        nav.navigationBar.layoutIfNeeded()
        XCTAssertNil(hosted.edge, "setHidesBackButton(false, animated: false) must clear leading readout edge")

        detail.navigationItem.leftItemsSupplementBackButton = false
        nav.navigationBar.setNeedsLayout()
        nav.navigationBar.layoutIfNeeded()
        XCTAssertEqual(hosted.edge, .leading, "next-turn leftItemsSupplementBackButton=false must align leading readout")

        // Prepending a hidden bar button item via non-KVO setLeftBarButtonItems leaves the hosted readout leading.
        let hiddenItem = UIBarButtonItem(title: "Hidden", style: .plain, target: nil, action: nil)
        hiddenItem.isHidden = true
        let originalLeft = try XCTUnwrap(detail.navigationItem.leftBarButtonItems)
        detail.navigationItem.setLeftBarButtonItems([hiddenItem] + originalLeft, animated: false)
        window?.layoutIfNeeded()
        nav.navigationBar.setNeedsLayout()
        nav.navigationBar.layoutIfNeeded()
        XCTAssertEqual(hosted.edge, .leading, "prepended hidden bar item must not push first visible hosted readout off .leading")

        // Making the prepended item visible moves the hosted readout off .leading during ordinary layout (no manual hosted.setNeedsLayout()).
        hiddenItem.isHidden = false
        window?.layoutIfNeeded()
        nav.navigationBar.setNeedsLayout()
        nav.navigationBar.layoutIfNeeded()
        XCTAssertNil(hosted.edge, "unhiding a preceding bar item must reconcile hosted edge without manual hosted layout")

        // Singular rightBarButtonItem assignment with a trailing HostedItemView reconciles .trailing edge.
        hiddenItem.isHidden = true
        let trailingHosted = HostedItemView(node: hosted.node, parent: detail.node)
        let trailingItem = UIBarButtonItem(customView: trailingHosted)
        detail.navigationItem.rightBarButtonItem = trailingItem
        nav.navigationBar.layoutIfNeeded()
        XCTAssertEqual(trailingHosted.edge, .trailing, "singular rightBarButtonItem assignment must reconcile trailing hosted edge")
    }

    func testNoTraitHidesBackReenablePreservesExplicitNilBackAction() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "navigation bar requires a hosted window scene") }
        let stub = RouteHatchBackStub()
        let (session, host, _, detail) = try pushNavBackDetail(in: scene, natives: stub)
        let backNode = try XCTUnwrap(node("back-detail"))
        for phasePrior in [true, false] {
            detail.navigationItem.backAction = nil
            var reenabled = false
            var sawContradiction = false
            let token = detail.navigationItem.observe(\.hidesBackButton, options: phasePrior ? [.prior] : []) { _, change in
                guard !reenabled, (!phasePrior || change.isPrior) else { return }
                reenabled = true
                session.presenter.apply(wireBatch([
                    ["op": "props", "id": Int(backNode.id), "set": [:], "clear": ["disabled"]],
                ]))
            }
            stub.onRoute = { event, controller, _ in
                guard event == .changed, let vc = controller as? RouteController, vc === detail else { return }
                if vc.projectedSource?.canGoBack == false || vc.navigationItem.hidesBackButton {
                    sawContradiction = true
                }
            }
            session.presenter.apply(wireBatch([["op": "props", "id": Int(backNode.id), "set": ["disabled": "true"], "clear": []]]))
            until("no-trait hidesBackButton re-enable settled (prior=\(phasePrior))") { reenabled && !host.transitioning }
            token.invalidate()
            XCTAssertFalse(sawContradiction, "observer phase prior=\(phasePrior) must not fire contradictory .changed")
            XCTAssertFalse(detail.navigationItem.hidesBackButton)
            XCTAssertNil(detail.navigationItem.backAction, "explicit nil backAction must survive phase prior=\(phasePrior) re-enable")
        }
    }

    func testExpandedSplitRootReconcilesLeadingHostedEdgeAcrossCollapse() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "split navigation bar requires a hosted window scene") }
        let compactFrame = scene.coordinateSpace.bounds
        let regularFrame = CGRect(x: 0, y: 0, width: 1100, height: 800)
        let session = try boot("SPLIT_BACK_GUARD", in: scene, frame: compactFrame, horizontal: .compact, natives: RouteHatchBackStub())
        let host = session.presenter.navigationHost
        until("compact split root settled") { host.split?.controller.isCollapsed == true && !host.transitioning }
        let columns = try XCTUnwrap(host.split)
        session.presenter.press(try XCTUnwrap(node("open-split-detail")).id)
        until("compact detail pushed") { columns.detailRoutes.count == 1 && columns.nested && !columns.adapting && !host.transitioning }
        let detail = try XCTUnwrap(columns.detailRoutes.first)
        let header = try XCTUnwrap(HeaderShape.bar(of: detail.node)?.header)
        let kids = (host.logicalChildren[header.id] ?? header.authoredChildNodes.map(\.id)).map(Int.init)
        session.presenter.apply(wireBatch([
            ["op": "create", "id": 9495, "kind": "view", "props": ["accessibilityRole": "status"], "style": ["width": 60, "height": 22]],
            ["op": "create", "id": 9496, "kind": "text", "props": ["text": "SP"]],
            ["op": "children", "id": 9495, "ids": [9496]],
            ["op": "children", "id": Int(header.id), "ids": [9495] + kids],
        ]))
        session.presenter.apply(wireBatch([["op": "frame", "id": 9495, "x": 0.0, "y": 0.0, "w": 60.0, "h": 22.0]]))
        until("split leading readout installed") { (detail.navigationItem.leftBarButtonItems?.first?.customView as? HostedItemView) != nil }
        let hosted = try XCTUnwrap(detail.navigationItem.leftBarButtonItems?.first?.customView as? HostedItemView)
        XCTAssertNil(hosted.edge)

        let testWindow = try XCTUnwrap(window)
        resizeSplitWindow(testWindow, frame: regularFrame, horizontal: .regular)
        until("expanded split settled") {
            !columns.controller.isCollapsed && !columns.nested && !columns.adapting && !host.splitRecordsPending
                && detail.navigationItem.backAction == nil
        }
        XCTAssertEqual(hosted.edge, .leading)

        resizeSplitWindow(testWindow, frame: compactFrame, horizontal: .compact)
        until("re-collapsed split settled") {
            columns.controller.isCollapsed && columns.nested && !columns.adapting && !host.splitRecordsPending
                && detail.navigationItem.backAction?.identifier == NavigationHost.exactBackActionID
        }
        XCTAssertNil(hosted.edge)
    }

    func testCollapsedSplitClearedBackActionPopsOnlyTopDetailRoute() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "split navigation bar requires a hosted window scene") }
        ExactGroupedLists.install()
        let compactFrame = CGRect(x: 0, y: 0, width: 402, height: 874)
        let stub = RouteHatchBackStub()
        var d1Ready = false
        var clearedSecond = false
        stub.onRoute = { event, controller, _ in
            guard d1Ready, event == .built, let vc = controller as? RouteController else { return }
            vc.navigationItem.backAction = nil
            clearedSecond = true
        }
        let session = try boot("SPLIT_BACK", in: scene, frame: compactFrame, horizontal: .compact, natives: stub)
        let host = session.presenter.navigationHost
        until("compact split root") { host.split?.controller.isCollapsed == true && !host.transitioning }
        let columns = try XCTUnwrap(host.split)
        session.presenter.press(try XCTUnwrap(node("row-a")).id)
        until("first detail pushed") { columns.detailRoutes.count == 1 && columns.nested && !columns.adapting && !host.transitioning }
        let d1 = try XCTUnwrap(columns.detailRoutes.first)
        d1Ready = true
        session.presenter.press(try XCTUnwrap(node("notes-a")).id)
        until("second detail pushed with cleared backAction") {
            columns.detailRoutes.count == 2 && columns.nested && clearedSecond
                && columns.detailRoutes.last?.viewIfLoaded?.window != nil
                && columns.detail.transitionCoordinator == nil && columns.list.transitionCoordinator == nil && !host.transitioning
        }
        let d2 = try XCTUnwrap(columns.detailRoutes.last)
        XCTAssertNil(d2.navigationItem.backAction)
        XCTAssertFalse(d2.navigationItem.hidesBackButton)
        XCTAssertTrue(type(of: d2.navigationItem) == UINavigationItem.self,
                      "RouteController must keep stock UINavigationItem so UIKit links _viewController")

        // Press UIKit's real rendered navigation-bar Back control on the active nested bar:
        // stock UINavigationItem keeps `_viewController` linked so UIKit pops only d2 -> [d1]
        // rather than popping the entire nested detail column back to the list root.
        window?.layoutIfNeeded()
        columns.list.navigationBar.layoutIfNeeded()
        columns.detail.navigationBar.layoutIfNeeded()
        func activeBackControl() -> UIControl? {
            columns.detail.navigationBar.drawnBackControl() ?? columns.list.navigationBar.drawnBackControl()
        }
        until("collapsed split rendered Back control (listHidden=\(columns.list.isNavigationBarHidden), detailHidden=\(columns.detail.isNavigationBarHidden), listTop=\(String(describing: columns.list.navigationBar.topItem?.title)), detailTop=\(String(describing: columns.detail.navigationBar.topItem?.title)))") {
            self.window?.layoutIfNeeded()
            return activeBackControl() != nil
        }
        let control = try XCTUnwrap(activeBackControl())
        let events: UIControl.Event = control.allControlEvents.contains(.touchUpInside) ? .touchUpInside : .primaryActionTriggered
        control.sendActions(for: events)
        until("default Back popped only d2 leaving detail column nested with d1") {
            columns.detailRoutes.count == 1 && columns.detail.viewControllers.count == 1
                && columns.detail.transitionCoordinator == nil && columns.list.transitionCoordinator == nil && !host.transitioning
        }
        XCTAssertTrue(columns.nested, "default Back from d2 must keep detail column nested inside list")
        XCTAssertTrue(columns.detail.viewControllers.first === d1, "default Back from d2 must leave d1 on detail stack")
        XCTAssertTrue(columns.list.viewControllers.contains(where: { $0 === columns.detail }),
                      "list navigationController must still hold nested detail column")
    }

    func testSyncSplitBackPostKVODisablingBackDoesNotEmitContradictoryHatch() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "split navigation bar requires a hosted window scene") }
        let compactFrame = CGRect(x: 0, y: 0, width: 402, height: 874)
        let stub = RouteHatchBackStub()
        let session = try boot("SPLIT_BACK_GUARD", in: scene, frame: compactFrame, horizontal: .compact, natives: stub)
        let host = session.presenter.navigationHost
        until("compact split root") { host.split?.controller.isCollapsed == true && !host.transitioning }
        let columns = try XCTUnwrap(host.split)
        session.presenter.press(try XCTUnwrap(node("open-split-detail")).id)
        until("first detail pushed") {
            columns.detailRoutes.count == 1 && columns.nested && !columns.adapting && !host.transitioning
                && columns.detailRoutes.first?.navigationItem.backAction?.identifier == NavigationHost.exactBackActionID
        }
        let d1 = try XCTUnwrap(columns.detailRoutes.first)
        let backNode = try XCTUnwrap(node("split-back"))
        var disabledInKVO = false
        var sawContradiction = false
        let obs = d1.navigationItem.observe(\.backAction, options: []) { item, _ in
            guard !disabledInKVO, item.backAction == nil else { return }
            disabledInKVO = true
            session.presenter.apply(wireBatch([
                ["op": "props", "id": Int(backNode.id), "set": ["disabled": "true"], "clear": []],
            ]))
        }
        stub.onRoute = { event, controller, _ in
            guard event == .changed, let vc = controller as? RouteController, vc === d1 else { return }
            if backNode.props["disabled"] == "true",
               (vc.projectedSource?.canGoBack == true || !vc.navigationItem.hidesBackButton) {
                sawContradiction = true
            }
        }
        // Trigger syncSplitBack clearing d1's backAction while sync holds a nested batch (e.g., via expansion during sync).
        let regularFrame = CGRect(x: 0, y: 0, width: 1100, height: 800)
        resizeSplitWindow(try XCTUnwrap(window), frame: regularFrame, horizontal: .regular)
        until("expanded and post-KVO disabled Back settled") {
            disabledInKVO && !columns.controller.isCollapsed && !columns.nested && !columns.adapting
                && d1.navigationItem.hidesBackButton && d1.projectedSource?.canGoBack == false
        }
        obs.invalidate()
        XCTAssertFalse(sawContradiction, "syncSplitBack must not emit .changed with canGoBack=true after post-KVO disabled Back")
    }

    func testColdBuiltHatchMutatingHeaderFontSizePreservesUpdatedFontSize() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "navigation bar requires a hosted window scene") }
        let stub = RouteHatchBackStub()
        stub.hatchesConnected = false
        let session = try boot("NAV_BACK_GUARD", in: scene, frame: CGRect(x: 0, y: 0, width: 393, height: 852), natives: stub)
        let host = session.presenter.navigationHost
        let tabs = try XCTUnwrap(host.tabController)
        session.presenter.press(try XCTUnwrap(node("tab-sessions")).id)
        until("sessions tab selected cold") { tabs.selectedIndex == 1 && host.primaryNavigation != nil }
        let nav = try XCTUnwrap(tabs.selectedViewController as? UINavigationController)
        session.presenter.press(try XCTUnwrap(node("open-detail")).id)
        until("detail pushed cold") {
            nav.viewControllers.count == 2 && nav.transitionCoordinator == nil && !host.transitioning
        }
        let detail = try XCTUnwrap(nav.topViewController as? RouteController)
        let detailHeader = try XCTUnwrap(HeaderShape.bar(of: detail.node)?.header)
        let heading = try XCTUnwrap(node("title-detail"))
        session.presenter.apply(wireBatch([
            ["op": "style", "id": Int(detailHeader.id), "style": ["font_family": 99, "written": ["font_family"]]],
            ["op": "style", "id": Int(heading.id), "style": ["font_size": 19, "written": ["font_size"]]],
        ]))
        until("header family applied at 19pt before replay") { detail.titleInk.hasHeaderFamily }
        var builtUpdatedFont = false
        defer { stub.onRoute = nil }
        stub.onRoute = { event, controller, _ in
            guard event == .built, let vc = controller as? RouteController, vc === detail, !builtUpdatedFont else { return }
            builtUpdatedFont = true
            session.presenter.apply(wireBatch([
                ["op": "style", "id": Int(heading.id), "style": ["font_size": 35, "written": ["font_size"]]],
            ]))
            host.prepareRoutes(nav.stackRoutes.compactMap { $0 as? RouteController }, in: nav)
        }
        stub.hatchesConnected = true
        host.replayHatches()
        XCTAssertTrue(builtUpdatedFont)
        let appliedFont = detail.navigationItem.standardAppearance?.titleTextAttributes[.font] as? UIFont
        XCTAssertEqual(appliedFont?.pointSize ?? 0, 35, accuracy: 0.5,
                       "outer afterHatch must not revert heading font size written by nested prepare during .built")
    }

    func testNoOpPrepareRoutesWalksEachRoutesHeaderOnce() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "navigation bar requires a hosted window scene") }
        let stub = RouteHatchBackStub()
        let (_, host, nav, _) = try pushNavBackDetail(in: scene, natives: stub)
        let routes = nav.stackRoutes.compactMap { $0 as? RouteController }
        // Warm once so steady state has zero Back writes.
        host.prepareRoutes(routes, in: nav)
        let before = HeaderRule.walked
        for _ in 0..<10 {
            host.prepareRoutes(routes, in: nav)
        }
        let perPass = (HeaderRule.walked - before) / 10
        XCTAssertEqual(perPass, 19,
                       "no-op prepareRoutes must stay at baseline 19 header walks per pass (got \(perPass))")
    }

    func testNonSyncingPrepareEndingRouteInHidesBackKVOSkipsZombieBuiltHatch() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "navigation bar requires a hosted window scene") }
        let stub = RouteHatchBackStub()
        let (session, host, nav, detail) = try pushNavBackDetail(in: scene, natives: stub)
        let backNode = try XCTUnwrap(node("back-detail"))
        var events: [RouteHatchEvent] = []
        var poppedInKVO = false
        stub.onRoute = { event, controller, _ in
            guard let vc = controller as? RouteController, vc === detail else { return }
            events.append(event)
        }
        // Disable Back via wire op on the node without running sync yet, then invoke non-syncing prepareRoutes.
        let token = detail.navigationItem.observe(\.hidesBackButton, options: []) { _, _ in
            guard !poppedInKVO else { return }
            poppedInKVO = true
            let panel = session.presenter.views.values.first { $0.props["id"] == "panel-sessions" }
            let app = session.presenter.views.values.first { $0.props["testId"] == "app" }
            if let panel, let app, let root = (host.logicalChildren[panel.id] ?? []).first {
                session.presenter.apply(wireBatch([
                    ["op": "children", "id": Int(panel.id), "ids": [Int(root)]],
                    ["op": "props", "id": Int(app.id), "set": ["navigationKey": "sessions"], "clear": []],
                ]))
            }
        }
        backNode.props["disabled"] = "true"
        host.prepareRoutes(nav.stackRoutes.compactMap { $0 as? RouteController }, in: nav)
        token.invalidate()
        XCTAssertTrue(poppedInKVO)
        XCTAssertEqual(events, [.ended], "ending a route during non-syncing prepareRoutes must not emit a zombie .built after .ended")
    }

    func testInactiveTabSplitPostureChangeUpdatesSplitBackAndHostedEdge() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "split tab requires a hosted window scene") }
        let regularFrame = CGRect(x: 0, y: 0, width: 1032, height: 1376)
        let compactFrame = CGRect(x: 0, y: 0, width: 402, height: 874)

        // 1. Disabling an inactive split tab detail's named #back and then collapsing must settle
        // hidesBackButton=true, backAction=nil, projectedSource.canGoBack=false, and hosted.edge=.leading.
        do {
            let session = try boot("SPLIT_TABS", in: scene, frame: regularFrame, horizontal: .regular, natives: RouteHatchBackStub())
            let host = session.presenter.navigationHost
            let rootContainer = try XCTUnwrap(host.container)
            session.presenter.apply(wireBatch([
                ["op": "props", "id": Int(rootContainer.id), "set": ["navigationBack": "back"], "clear": []],
            ]))
            until("split tab ready") { host.split != nil && host.split?.controller.isCollapsed == false && !host.transitioning }
            let splitColumns = try XCTUnwrap(host.split)
            let openRow = try XCTUnwrap(node("library-North"))
            session.presenter.press(openRow.id)
            until("split tab expanded with detail") {
                splitColumns.detailRoutes.count == 1 && !splitColumns.adapting && !host.transitioning
            }
            let detail = try XCTUnwrap(splitColumns.detailRoutes.first)
            let header = try XCTUnwrap(HeaderShape.bar(of: detail.node)?.header)
            let headerKids = (host.logicalChildren[header.id] ?? header.authoredChildNodes.map(\.id)).map(Int.init)
            let detailKids = (host.logicalChildren[detail.node.id] ?? detail.node.authoredChildNodes.map(\.id)).map(Int.init)
            session.presenter.apply(wireBatch([
                ["op": "create", "id": 9501, "kind": "button", "props": ["id": "back", "testId": "inactive-back"], "handlers": ["press"]],
                ["op": "create", "id": 9502, "kind": "text", "props": ["text": "Back"]],
                ["op": "children", "id": 9501, "ids": [9502]],
                ["op": "children", "id": Int(detail.node.id), "ids": detailKids + [9501]],
                ["op": "create", "id": 9503, "kind": "view", "props": ["accessibilityRole": "status"], "style": ["width": 56, "height": 22]],
                ["op": "create", "id": 9504, "kind": "text", "props": ["text": "IN"]],
                ["op": "children", "id": 9503, "ids": [9504]],
                ["op": "children", "id": Int(header.id), "ids": [9503] + headerKids],
            ]))
            session.presenter.apply(wireBatch([["op": "frame", "id": 9503, "x": 0.0, "y": 0.0, "w": 56.0, "h": 22.0]]))
            until("expanded split detail has hosted readout and canGoBack") {
                (detail.navigationItem.leftBarButtonItems?.first?.customView as? HostedItemView) != nil
                    && detail.expandedSplitRoot && detail.projectedSource?.canGoBack == true
            }
            let hosted = try XCTUnwrap(detail.navigationItem.leftBarButtonItems?.first?.customView as? HostedItemView)
            XCTAssertEqual(hosted.edge, .leading)

            // Switch to Profile tab so Library split becomes inactive.
            session.presenter.press(try XCTUnwrap(node("tab-profile")).id)
            until("switched away from split tab") { host.split == nil && host.primaryNavigation != nil }

            // Disable Library detail's named #back while inactive, then collapse the offscreen split.
            session.presenter.apply(wireBatch([
                ["op": "props", "id": 9501, "set": ["disabled": "true"], "clear": []],
            ]))
            resizeSplitWindow(try XCTUnwrap(window), frame: compactFrame, horizontal: .compact)
            splitColumns.controller.traitOverrides.horizontalSizeClass = .compact
            splitColumns.controller.view.frame = compactFrame
            splitColumns.controller.view.setNeedsLayout()
            splitColumns.controller.view.layoutIfNeeded()
            until("inactive split collapsed after offscreen Back disable") {
                splitColumns.controller.isCollapsed && !splitColumns.adapting && !detail.expandedSplitRoot
            }
            XCTAssertFalse(host.canInvokeBack(from: detail.node))
            XCTAssertNil(detail.navigationItem.backAction, "inactive split collapse must not install Exact backAction when #back was disabled offscreen")
            XCTAssertTrue(detail.navigationItem.hidesBackButton, "inactive split collapse must project hidesBackButton=true when #back was disabled offscreen")
            XCTAssertEqual(detail.projectedSource?.canGoBack, false)
            XCTAssertEqual(hosted.edge, .leading, "hidden Back on collapsed inactive split must keep leading hosted edge")
            endCurrentSession()
        }

        // 2. KVO observer disabling #back during syncInactiveSplit -> syncSplitBack (while syncing == true)
        // must still reconcile hidesBackButton=true, backAction=nil, and projectedSource.canGoBack=false.
        do {
            let session = try boot("SPLIT_TABS", in: scene, frame: regularFrame, horizontal: .regular, natives: RouteHatchBackStub())
            let host = session.presenter.navigationHost
            let rootContainer = try XCTUnwrap(host.container)
            session.presenter.apply(wireBatch([
                ["op": "props", "id": Int(rootContainer.id), "set": ["navigationBack": "back"], "clear": []],
            ]))
            until("split tab 2 ready") { host.split != nil && host.split?.controller.isCollapsed == false && !host.transitioning }
            let splitColumns = try XCTUnwrap(host.split)
            session.presenter.press(try XCTUnwrap(node("library-North")).id)
            until("split tab 2 expanded with detail") {
                splitColumns.detailRoutes.count == 1 && !splitColumns.adapting && !host.transitioning
            }
            let detail = try XCTUnwrap(splitColumns.detailRoutes.first)
            let detailKids = (host.logicalChildren[detail.node.id] ?? detail.node.authoredChildNodes.map(\.id)).map(Int.init)
            session.presenter.apply(wireBatch([
                ["op": "create", "id": 9511, "kind": "button", "props": ["id": "back", "testId": "inactive-kvo-back"], "handlers": ["press"]],
                ["op": "create", "id": 9512, "kind": "text", "props": ["text": "Back"]],
                ["op": "children", "id": 9511, "ids": [9512]],
                ["op": "children", "id": Int(detail.node.id), "ids": detailKids + [9511]],
            ]))
            until("split tab 2 detail has back control") { detail.projectedSource?.canGoBack == true }

            session.presenter.press(try XCTUnwrap(node("tab-profile")).id)
            until("switched to profile 2") { host.split == nil && host.primaryNavigation != nil }

            var disabledInKVO = false
            let obs = detail.navigationItem.observe(\.backAction, options: []) { item, _ in
                guard !disabledInKVO, item.backAction?.identifier == NavigationHost.exactBackActionID else { return }
                disabledInKVO = true
                session.presenter.apply(wireBatch([
                    ["op": "props", "id": 9511, "set": ["disabled": "true"], "clear": []],
                ]))
            }
            resizeSplitWindow(try XCTUnwrap(window), frame: compactFrame, horizontal: .compact)
            splitColumns.controller.traitOverrides.horizontalSizeClass = .compact
            splitColumns.controller.view.frame = compactFrame
            splitColumns.controller.view.setNeedsLayout()
            splitColumns.controller.view.layoutIfNeeded()
            until("inactive split KVO disable settled") {
                disabledInKVO && splitColumns.controller.isCollapsed && !splitColumns.adapting
                    && detail.navigationItem.hidesBackButton && detail.navigationItem.backAction == nil
            }
            obs.invalidate()
            XCTAssertEqual(detail.projectedSource?.canGoBack, false)
            XCTAssertTrue(detail.navigationItem.hidesBackButton)
            XCTAssertNil(detail.navigationItem.backAction)
            endCurrentSession()
        }
    }

    func testHidesBackObserverPoppingPredecessorRecomputesRootStackPosition() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "navigation bar requires a hosted window scene") }
        let stub = RouteHatchBackStub()
        let (session, host, nav, detail) = try pushNavBackDetail(in: scene, natives: stub)
        let backNode = try XCTUnwrap(node("back-detail"))
        let panel = try XCTUnwrap(session.presenter.views.values.first { $0.props["id"] == "panel-sessions" })
        var mutatedStack = false
        var sawBadHatch = false
        let token = detail.navigationItem.observe(\.hidesBackButton, options: []) { _, _ in
            guard !mutatedStack else { return }
            mutatedStack = true
            // Remove predecessor so detail becomes the sole stack root, and re-enable Back.
            session.presenter.apply(wireBatch([
                ["op": "children", "id": Int(panel.id), "ids": [Int(detail.node.id)]],
                ["op": "props", "id": Int(backNode.id), "set": [:], "clear": ["disabled"]],
            ]))
        }
        stub.onRoute = { event, controller, _ in
            guard event == .changed, let vc = controller as? RouteController, vc === detail else { return }
            if !vc.pushed && (vc.projectedSource?.canGoBack == true || vc.navigationItem.backAction != nil) {
                sawBadHatch = true
            }
        }
        session.presenter.apply(wireBatch([
            ["op": "props", "id": Int(backNode.id), "set": ["disabled": "true"], "clear": []],
        ]))
        until("detail promoted to sole root after hidesBackButton observer") {
            mutatedStack && nav.viewControllers.count == 1 && nav.viewControllers.first === detail && !host.transitioning
        }
        token.invalidate()
        XCTAssertFalse(sawBadHatch, "promoting detail to sole stack root inside hidesBackButton KVO must not hatch with canGoBack=true or backAction")
        XCTAssertFalse(detail.pushed)
        XCTAssertEqual(detail.projectedSource?.canGoBack, false)
        XCTAssertNil(detail.navigationItem.backAction)
        XCTAssertFalse(detail.navigationItem.hidesBackButton)
    }

    func testCollapsedSplitIncomingDetailPushAndReplaceUsesIncomingRoutesForBackOwnership() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "split navigation bar requires a hosted window scene") }
        ExactGroupedLists.install()
        let compactFrame = CGRect(x: 0, y: 0, width: 402, height: 874)
        let stub = RouteHatchBackStub()
        var builtSeen: [(testId: String, hasBackAction: Bool)] = []
        var changedCount: [String: Int] = [:]
        stub.onRoute = { event, controller, _ in
            guard let vc = controller as? RouteController, let testId = vc.node.props["testId"] else { return }
            if event == .built {
                builtSeen.append((testId, vc.navigationItem.backAction != nil))
            } else if event == .changed {
                changedCount[testId, default: 0] += 1
            }
        }
        let session = try boot("SPLIT_BACK", in: scene, frame: compactFrame, horizontal: .compact, natives: stub)
        let host = session.presenter.navigationHost
        until("compact split back root") { host.split?.controller.isCollapsed == true && !host.transitioning }
        let columns = try XCTUnwrap(host.split)

        // 1. Pushing a no-#back single detail ("page-page") must NOT install Exact backAction before .built.
        builtSeen.removeAll()
        changedCount.removeAll()
        session.presenter.press(try XCTUnwrap(node("row-page")).id)
        until("page detail pushed") {
            columns.detailRoutes.count == 1 && columns.nested && !columns.adapting && !host.transitioning
                && columns.detailRoutes.first?.node.props["testId"] == "page-page"
        }
        XCTAssertEqual(builtSeen.last?.testId, "page-page")
        XCTAssertEqual(builtSeen.last?.hasBackAction, false,
                       "no-#back collapsed detail must have backAction == nil during .built")
        XCTAssertNil(columns.detailRoutes.first?.navigationItem.backAction)
        XCTAssertEqual(changedCount["page-page", default: 0], 0,
                       "no-#back collapsed detail push must not emit spurious .changed from syncSplitBack")

        // 2. Replacing [root, page] with [root, book-d] (which declares #back) must install Exact backAction before .built.
        builtSeen.removeAll()
        changedCount.removeAll()
        session.presenter.press(try XCTUnwrap(node("row-replace")).id)
        until("book-d replaced page-page") {
            columns.detailRoutes.count == 1 && columns.nested && !columns.adapting && !host.transitioning
                && columns.detailRoutes.first?.node.props["testId"] == "book-d"
        }
        XCTAssertEqual(builtSeen.first(where: { $0.testId == "book-d" })?.hasBackAction, true,
                       "replacing no-#back detail with #back detail must install Exact backAction before .built")
        XCTAssertEqual(changedCount["book-d", default: 0], 0,
                       "replacing no-#back detail with #back detail must not emit spurious .changed from syncSplitBack")

        // 3. Pushing multi-route detail [root, book-c, notes-c] must leave book-c without Exact backAction at .built.
        builtSeen.removeAll()
        changedCount.removeAll()
        session.presenter.press(try XCTUnwrap(node("row-show-notes")).id)
        until("multi-route book-c + notes-c pushed") {
            columns.detailRoutes.count == 2 && columns.nested && !columns.adapting && !host.transitioning
                && columns.detailRoutes.last?.node.props["testId"] == "notes-page"
        }
        XCTAssertEqual(builtSeen.first(where: { $0.testId == "book-c" })?.hasBackAction, false,
                       "first route of multi-route collapsed detail must have backAction == nil during .built")
        XCTAssertEqual(builtSeen.first(where: { $0.testId == "notes-page" })?.hasBackAction, true,
                       "second route of multi-route collapsed detail must have Exact backAction during .built")
        XCTAssertEqual(changedCount["book-c", default: 0], 0)
    }

    func testHidesBackRoundTripDuringKVODispatchesChangedToPreserveHatchHidesBack() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "navigation bar requires a hosted window scene") }
        let stub = RouteHatchBackStub()
        var detailChangedCount = 0
        stub.onRoute = { event, controller, _ in
            guard let vc = controller as? RouteController, vc.node.props["testId"] == "route-detail" else { return }
            vc.navigationItem.hidesBackButton = true
            if event == .changed { detailChangedCount += 1 }
        }
        let (session, host, _, detail) = try pushNavBackDetail(in: scene, natives: stub)
        XCTAssertTrue(detail.navigationItem.hidesBackButton)
        let backNode = try XCTUnwrap(node("back-detail"))
        var reenabled = false
        let token = detail.navigationItem.observe(\.hidesBackButton, options: []) { _, _ in
            guard !reenabled else { return }
            reenabled = true
            session.presenter.apply(wireBatch([
                ["op": "props", "id": Int(backNode.id), "set": [:], "clear": ["disabled"]],
            ]))
        }
        detailChangedCount = 0
        session.presenter.apply(wireBatch([
            ["op": "props", "id": Int(backNode.id), "set": ["disabled": "true"], "clear": []],
        ]))
        until("hidesBackButton round-trip settled") { reenabled && !host.transitioning && detailChangedCount > 0 }
        token.invalidate()
        XCTAssertGreaterThanOrEqual(detailChangedCount, 1,
                                    "applyHidesBackButton writing during a disable/re-enable round-trip must re-run .changed")
        XCTAssertTrue(detail.navigationItem.hidesBackButton,
                      "hatch must regain its hidesBackButton = true after Exact's round-trip write")
    }

    func testHidesBackObserverRemovingNativePredecessorAndABARevertUpdatesStackPosition() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "navigation bar requires a hosted window scene") }
        // 1. Removing a non-RouteController native predecessor ([nativeVC, route] -> [route]) inside hidesBackButton KVO.
        do {
            let session = try boot("NAV_BACK_GUARD", in: scene, frame: CGRect(x: 0, y: 0, width: 393, height: 852), natives: RouteHatchBackStub())
            let host = session.presenter.navigationHost
            let tabs = try XCTUnwrap(host.tabController)
            session.presenter.press(try XCTUnwrap(node("tab-sessions")).id)
            until("sessions tab selected") { tabs.selectedIndex == 1 && host.primaryNavigation != nil }
            let nav = try XCTUnwrap(tabs.selectedViewController as? UINavigationController)
            let rootRoute = try XCTUnwrap(nav.stackRoutes.first as? RouteController)
            let nativePredecessor = UIViewController()
            nav.setViewControllers([nativePredecessor, rootRoute], animated: false)
            host.prepareRoutes([rootRoute], in: nav)
            XCTAssertTrue(rootRoute.pushed)
            XCTAssertEqual(rootRoute.projectedSource?.canGoBack, true)

            // Disable back (via authored back node on root? No: inject a disabled hidesBack change via nav.stackFront removal).
            var removedNative = false
            let token = rootRoute.navigationItem.observe(\.hidesBackButton, options: []) { _, _ in
                guard !removedNative else { return }
                removedNative = true
                nav.setViewControllers([rootRoute], animated: false)
            }
            // Reset projectedHidesBack so applyHidesBackButton writes hidesBackButton=false and notifies the observer.
            rootRoute.projectedHidesBack = true
            host.prepareRoutes([rootRoute], in: nav)
            token.invalidate()
            XCTAssertTrue(removedNative)
            XCTAssertEqual(nav.viewControllers.count, 1)
            XCTAssertTrue(nav.viewControllers.first === rootRoute)
            XCTAssertFalse(rootRoute.pushed, "removing native predecessor in KVO must clear pushed")
            XCTAssertEqual(rootRoute.projectedSource?.canGoBack, false, "sole root after removing native predecessor must have canGoBack=false")
            XCTAssertNil(rootRoute.navigationItem.backAction)
            XCTAssertFalse(rootRoute.navigationItem.hidesBackButton)
            endCurrentSession()
        }

        // 2. Direct nav A -> B -> A revert inside settle loop must track the final reverted position.
        do {
            let (session, host, nav, detail) = try pushNavBackDetail(in: scene, natives: RouteHatchBackStub())
            let root = try XCTUnwrap(nav.stackRoutes.first as? RouteController)
            let backNode = try XCTUnwrap(node("back-detail"))
            var step = 0
            let token = detail.navigationItem.observe(\.hidesBackButton, options: []) { _, _ in
                step += 1
                if step == 1 {
                    nav.setViewControllers([detail], animated: false)
                } else if step == 2 {
                    nav.setViewControllers([root, detail], animated: false)
                }
            }
            session.presenter.apply(wireBatch([
                ["op": "props", "id": Int(backNode.id), "set": ["disabled": "true"], "clear": []],
            ]))
            until("A->B->A stack revert settled") { step >= 2 && !host.transitioning }
            token.invalidate()
            XCTAssertEqual(nav.viewControllers.count, 2)
            XCTAssertTrue(detail.pushed, "A -> B -> A revert must restore pushed == true")
            XCTAssertTrue(detail.navigationItem.hidesBackButton, "disabled Back on restored pushed route must hide Back")
            XCTAssertNil(detail.navigationItem.backAction)
            endCurrentSession()
        }
    }

    func testHasAuthoredBackMatchesHeaderRuleAcrossAuthoredAndOptedOutControls() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "header parity check requires a hosted window scene") }
        let (session, _, _, _) = try pushNavBackDetail(in: scene, natives: RouteHatchBackStub())
        let presenter = session.presenter
        func buildRoute(id: Int, headerStyle: [String: Any] = [:], headerChildren: [[String: Any]], childIDs: [Int]) throws -> NodeView {
            var ops: [[String: Any]] = [
                ["op": "create", "id": id, "kind": "view", "props": ["navigationKey": "parity-\(id)"]],
                ["op": "create", "id": id + 1, "kind": "view", "props": ["semanticTag": "header"], "style": headerStyle],
                ["op": "create", "id": id + 2, "kind": "text", "props": ["text": "Title", "accessibilityRole": "heading"]],
            ]
            ops += headerChildren
            ops += [
                ["op": "children", "id": id + 1, "ids": [id + 2] + childIDs],
                ["op": "children", "id": id, "ids": [id + 1]],
            ]
            presenter.apply(wireBatch(ops))
            return try XCTUnwrap(presenter.views[UInt32(id)])
        }

        // Ordinary button with id="back" inside header -> authoredBack == false when bar projects it as UIKit Back,
        // authoredBack == true when header or button is opted out (appearance: none) and enabled.
        let projectedRoute = try buildRoute(
            id: 9600,
            headerChildren: [
                ["op": "create", "id": 9603, "kind": "button", "props": ["id": "back"], "handlers": ["press"]],
                ["op": "create", "id": 9604, "kind": "text", "props": ["text": "Back"]],
                ["op": "children", "id": 9603, "ids": [9604]],
            ],
            childIDs: [9603]
        )
        let projectedShape = try XCTUnwrap(HeaderShape.bar(of: projectedRoute, back: "back", backIsUIKits: true))
        XCTAssertEqual(projectedShape.authoredBack, false)
        XCTAssertEqual(HeaderShape.hasAuthoredBack(of: projectedRoute, back: "back", backIsUIKits: true), projectedShape.authoredBack)

        let optedOutBtnRoute = try buildRoute(
            id: 9610,
            headerChildren: [
                ["op": "create", "id": 9613, "kind": "button", "props": ["id": "back"], "handlers": ["press"],
                 "style": ["appearance": "none", "written": ["appearance"]]],
                ["op": "create", "id": 9614, "kind": "text", "props": ["text": "Back"]],
                ["op": "children", "id": 9613, "ids": [9614]],
            ],
            childIDs: [9613]
        )
        let optedOutBtnShape = try XCTUnwrap(HeaderShape.bar(of: optedOutBtnRoute, back: "back", backIsUIKits: true))
        XCTAssertEqual(optedOutBtnShape.authoredBack, true)
        XCTAssertEqual(HeaderShape.hasAuthoredBack(of: optedOutBtnRoute, back: "back", backIsUIKits: true), optedOutBtnShape.authoredBack)

        let disabledOptedOutRoute = try buildRoute(
            id: 9620,
            headerChildren: [
                ["op": "create", "id": 9623, "kind": "button", "props": ["id": "back", "disabled": "true"], "handlers": ["press"],
                 "style": ["appearance": "none", "written": ["appearance"]]],
                ["op": "create", "id": 9624, "kind": "text", "props": ["text": "Back"]],
                ["op": "children", "id": 9623, "ids": [9624]],
            ],
            childIDs: [9623]
        )
        let disabledShape = try XCTUnwrap(HeaderShape.bar(of: disabledOptedOutRoute, back: "back", backIsUIKits: true))
        XCTAssertEqual(disabledShape.authoredBack, true)
        XCTAssertEqual(HeaderShape.hasAuthoredBack(of: disabledOptedOutRoute, back: "back", backIsUIKits: true), disabledShape.authoredBack)

        let inertOptedOutRoute = try buildRoute(
            id: 9625,
            headerChildren: [
                ["op": "create", "id": 9628, "kind": "button", "props": ["id": "back"],
                 "style": ["appearance": "none", "written": ["appearance"]]],
                ["op": "create", "id": 9629, "kind": "text", "props": ["text": "Back"]],
                ["op": "children", "id": 9628, "ids": [9629]],
            ],
            childIDs: [9628]
        )
        let inertShape = try XCTUnwrap(HeaderShape.bar(of: inertOptedOutRoute, back: "back", backIsUIKits: true))
        XCTAssertEqual(inertShape.authoredBack, false)
        XCTAssertEqual(HeaderShape.hasAuthoredBack(of: inertOptedOutRoute, back: "back", backIsUIKits: true), inertShape.authoredBack)

        let popoverBackRoute = try buildRoute(
            id: 9630,
            headerStyle: ["appearance": "none", "written": ["appearance"]],
            headerChildren: [
                ["op": "create", "id": 9633, "kind": "view", "props": ["popover": "auto"]],
                ["op": "create", "id": 9634, "kind": "button", "props": ["id": "back"], "handlers": ["press"]],
                ["op": "children", "id": 9633, "ids": [9634]],
            ],
            childIDs: [9633]
        )
        XCTAssertFalse(HeaderShape.hasAuthoredBack(of: popoverBackRoute, back: "back", backIsUIKits: true),
                       "popover subtree inside opted-out header must not count as authored Back")

        let hiddenBackRoute = try buildRoute(
            id: 9640,
            headerStyle: ["appearance": "none", "written": ["appearance"]],
            headerChildren: [
                ["op": "create", "id": 9643, "kind": "button", "props": ["id": "back"], "handlers": ["press"],
                 "style": ["display": "none"]],
            ],
            childIDs: [9643]
        )
        XCTAssertFalse(HeaderShape.hasAuthoredBack(of: hiddenBackRoute, back: "back", backIsUIKits: true),
                       "display:none button inside opted-out header must not count as authored Back")

        // Pushed route with a two-heading header and an enabled named Back button styled
        // `appearance: none; visibility: hidden` (`Fact.unseen`, inherited onto its text child)
        // must NOT hide UIKit's visible Back button.
        let unseenTwoHeadingRoute = try buildRoute(
            id: 9650,
            headerChildren: [
                ["op": "create", "id": 9653, "kind": "text", "props": ["text": "Subtitle", "accessibilityRole": "heading"]],
                ["op": "create", "id": 9654, "kind": "button", "props": ["id": "back"], "handlers": ["press"],
                 "style": ["appearance": "none", "visibility": "hidden", "written": ["appearance", "visibility"]]],
                ["op": "create", "id": 9655, "kind": "text", "props": ["text": "Back"],
                 "style": ["visibility": "hidden"]],
                ["op": "children", "id": 9654, "ids": [9655]],
            ],
            childIDs: [9653, 9654]
        )
        XCTAssertNil(HeaderShape.bar(of: unseenTwoHeadingRoute, back: "back", backIsUIKits: true),
                     "two-heading header falls back to .back rather than projecting header")
        XCTAssertFalse(HeaderShape.hasAuthoredBack(of: unseenTwoHeadingRoute, back: "back", backIsUIKits: true),
                       "visibility:hidden opted-out Back button in a two-heading header must not count as authored Back")

        let unseenOptedOutSingleHeading = try buildRoute(
            id: 9660,
            headerChildren: [
                ["op": "create", "id": 9663, "kind": "button", "props": ["id": "back"], "handlers": ["press"],
                 "style": ["appearance": "none", "visibility": "hidden", "written": ["appearance", "visibility"]]],
                ["op": "create", "id": 9664, "kind": "text", "props": ["text": "Back"],
                 "style": ["visibility": "hidden"]],
                ["op": "children", "id": 9663, "ids": [9664]],
            ],
            childIDs: [9663]
        )
        let unseenSingleShape = try XCTUnwrap(HeaderShape.bar(of: unseenOptedOutSingleHeading, back: "back", backIsUIKits: true))
        XCTAssertEqual(unseenSingleShape.authoredBack, false,
                       "visibility:hidden opted-out Back button must not hide UIKit's visible Back button")
        XCTAssertEqual(HeaderShape.hasAuthoredBack(of: unseenOptedOutSingleHeading, back: "back", backIsUIKits: true),
                       unseenSingleShape.authoredBack)

        // Kernel parity (`bars.rs` UNSHOWN = LAYER | HIDDEN): a `visibility: hidden` first search field
        // inside an opted-out header still consumes the header's single search slot so a second visible
        // search field named `id="back"` does not count as authored Back.
        let hiddenSearchSlotRoute = try buildRoute(
            id: 9670,
            headerStyle: ["appearance": "none", "written": ["appearance"]],
            headerChildren: [
                ["op": "create", "id": 9673, "kind": "input", "props": ["type": "search"],
                 "style": ["visibility": "hidden", "written": ["visibility"]]],
                ["op": "create", "id": 9674, "kind": "input", "props": ["type": "search", "id": "back"]],
            ],
            childIDs: [9673, 9674]
        )
        XCTAssertFalse(HeaderShape.hasAuthoredBack(of: hiddenSearchSlotRoute, back: "back", backIsUIKits: true),
                       "visibility:hidden first search must still consume the search role slot to match kernel/src/bars.rs")
    }

    func testTraitRefreshDuringCollapsedSplitPushPreservesIncomingDetailRoutesAndListRoot() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "split navigation bar requires a hosted window scene") }
        ExactGroupedLists.install()
        let compactFrame = CGRect(x: 0, y: 0, width: 402, height: 874)
        let stub = RouteHatchBackStub()
        var notesBuiltBeforeInstall: Bool?
        var bookChangedSawBackAction: [Bool] = []
        var trackEvents = false
        weak var trackedDetailNav: UINavigationController?
        stub.onRoute = { event, controller, _ in
            guard trackEvents, let vc = controller as? RouteController, let testId = vc.node.props["testId"] else { return }
            if event == .built, testId == "notes-page", notesBuiltBeforeInstall == nil {
                notesBuiltBeforeInstall = trackedDetailNav?.viewControllers.contains(where: { $0 === vc }) == false
            } else if event == .changed, testId == "book-a" {
                bookChangedSawBackAction.append(vc.navigationItem.backAction != nil)
            }
        }
        let session = try boot("SPLIT_BACK", in: scene, frame: compactFrame, horizontal: .compact, natives: stub)
        let host = session.presenter.navigationHost
        until("compact split back root") { host.split?.controller.isCollapsed == true && !host.transitioning }
        let columns = try XCTUnwrap(host.split)
        trackedDetailNav = columns.detail

        session.presenter.press(try XCTUnwrap(node("row-a")).id)
        until("book-a pushed with Exact backAction") {
            columns.detailRoutes.count == 1 && columns.nested && !columns.adapting && !host.transitioning
                && columns.detailRoutes.first?.node.props["testId"] == "book-a"
                && columns.detailRoutes.first?.navigationItem.backAction?.identifier == NavigationHost.exactBackActionID
        }
        let bookA = try XCTUnwrap(columns.detailRoutes.first)
        let testWindow = try XCTUnwrap(window)
        var flippedTraits = false
        let token = bookA.navigationItem.observe(\.backAction, options: [.new]) { item, _ in
            // Trigger trait refresh once during Exact's clear of book-a's backAction.
            guard !flippedTraits, item.backAction == nil else { return }
            flippedTraits = true
            testWindow.overrideUserInterfaceStyle = .dark
            testWindow.updateTraitsIfNeeded()
        }
        trackEvents = true
        session.presenter.press(try XCTUnwrap(node("notes-a")).id)
        until("notes-a pushed after trait refresh during backAction clear") {
            columns.detailRoutes.count == 2 && columns.nested && !columns.adapting && !host.transitioning
                && columns.detailRoutes.last?.node.props["testId"] == "notes-page" && flippedTraits
        }
        token.invalidate()
        testWindow.overrideUserInterfaceStyle = .unspecified
        XCTAssertTrue(flippedTraits)
        XCTAssertEqual(notesBuiltBeforeInstall, true,
                       "appearance refresh inside backAction KVO must not displace incoming notes-a before .built")
        XCTAssertFalse(bookChangedSawBackAction.contains(true),
                       "book-a .changed hatch during appearance refresh must see backAction == nil, not stale Exact Back")
        XCTAssertNil(bookA.navigationItem.backAction)
        XCTAssertEqual(columns.detailRoutes.last?.navigationItem.backAction?.identifier, NavigationHost.exactBackActionID)
    }

    func testSplitDetailAppendOrPopDuringBackActionKVOConvergesOwnershipInPrepareRoutesAndSyncSplitBack() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "split navigation bar requires a hosted window scene") }
        ExactGroupedLists.install()
        let compactFrame = scene.coordinateSpace.bounds
        let regularFrame = CGRect(x: 0, y: 0, width: 1100, height: 800)
        let stub = RouteHatchBackStub()
        var bookChangedBackActions: [Bool] = []
        var trackBookChanged = false
        stub.onRoute = { event, controller, _ in
            guard trackBookChanged, event == .changed, let vc = controller as? RouteController,
                  vc.node.props["testId"] == "book-a" else { return }
            bookChangedBackActions.append(vc.navigationItem.backAction != nil)
        }
        let session = try boot("SPLIT_BACK", in: scene, frame: compactFrame, horizontal: .compact, natives: stub)
        let host = session.presenter.navigationHost
        until("compact split root") { host.split?.controller.isCollapsed == true && !host.transitioning }
        let columns = try XCTUnwrap(host.split)
        session.presenter.press(try XCTUnwrap(node("row-a")).id)
        until("book-a pushed") {
            columns.detailRoutes.count == 1 && columns.nested && !columns.adapting && !host.transitioning
                && columns.detailRoutes.first?.node.props["testId"] == "book-a"
        }
        session.presenter.press(try XCTUnwrap(node("notes-a")).id)
        until("notes-a pushed over book-a") {
            columns.detailRoutes.count == 2 && columns.nested && !columns.adapting && !host.transitioning
                && columns.detailRoutes.last?.node.props["testId"] == "notes-page"
        }
        let bookA = try XCTUnwrap(columns.detailRoutes.first)
        let notesA = try XCTUnwrap(columns.detailRoutes.last)
        let listRoot = try XCTUnwrap(columns.list.stackRoutes.first as? RouteController)
        XCTAssertNil(bookA.navigationItem.backAction)

        // 1. prepareRoutes: appending d2 during d1's backAction install KVO must settle backAction back to nil.
        columns.detail.setViewControllers([bookA], animated: false)
        bookChangedBackActions.removeAll()
        trackBookChanged = true
        var appendedInPrepare = false
        var obs = bookA.navigationItem.observe(\.backAction, options: [.new]) { item, _ in
            // Mutate detail stack once when Exact installs backAction on book-a.
            guard !appendedInPrepare, item.backAction?.identifier == NavigationHost.exactBackActionID else { return }
            appendedInPrepare = true
            columns.detail.setViewControllers([bookA, notesA], animated: false)
        }
        host.prepareRoutes([bookA], in: columns.detail, splitListRoot: listRoot, replacesRoutes: true)
        obs.invalidate()
        trackBookChanged = false
        XCTAssertTrue(appendedInPrepare)
        XCTAssertNil(bookA.navigationItem.backAction,
                     "prepareRoutes must clear Exact backAction once d2 is appended during install KVO")
        XCTAssertFalse(bookChangedBackActions.contains(true),
                       "prepareRoutes must not dispatch .changed with stale Exact backAction after d2 append")

        // 2. prepareRoutes: popping d2 during d1's backAction clear KVO must re-install Exact backAction.
        columns.detail.setViewControllers([bookA], animated: false)
        host.prepareRoutes([bookA], in: columns.detail, splitListRoot: listRoot, replacesRoutes: true)
        XCTAssertEqual(bookA.navigationItem.backAction?.identifier, NavigationHost.exactBackActionID)
        columns.detail.setViewControllers([bookA, notesA], animated: false)
        bookChangedBackActions.removeAll()
        trackBookChanged = true
        var poppedInPrepare = false
        obs = bookA.navigationItem.observe(\.backAction, options: [.new]) { item, _ in
            // Pop d2 once when Exact clears backAction on book-a.
            guard !poppedInPrepare, item.backAction == nil else { return }
            poppedInPrepare = true
            columns.detail.setViewControllers([bookA], animated: false)
        }
        host.prepareRoutes([bookA, notesA], in: columns.detail, splitListRoot: listRoot, replacesRoutes: true)
        obs.invalidate()
        trackBookChanged = false
        XCTAssertTrue(poppedInPrepare)
        XCTAssertEqual(bookA.navigationItem.backAction?.identifier, NavigationHost.exactBackActionID,
                       "prepareRoutes must re-install Exact backAction once d2 is popped during clear KVO")
        XCTAssertFalse(bookChangedBackActions.contains(false),
                       "prepareRoutes must not dispatch .changed with nil backAction after d2 pop")

        // 3. syncSplitBack: appending d2 during d1's backAction install KVO must settle via prepareRoutes before hatching.
        let testWindow = try XCTUnwrap(window)
        resizeSplitWindow(testWindow, frame: regularFrame, horizontal: .regular)
        until("expanded split settled with book-a alone and backAction cleared") {
            !columns.controller.isCollapsed && !columns.nested && !columns.adapting
                && !host.splitRecordsPending && columns.detailRoutes.count == 1
                && bookA.navigationItem.backAction == nil
        }
        bookChangedBackActions.removeAll()
        trackBookChanged = true
        var appendedInSync = false
        obs = bookA.navigationItem.observe(\.backAction, options: [.new]) { item, _ in
            // Append d2 once during syncSplitBack's install of Exact backAction on re-collapse.
            guard !appendedInSync, item.backAction?.identifier == NavigationHost.exactBackActionID else { return }
            appendedInSync = true
            columns.detail.setViewControllers([bookA, notesA], animated: false)
        }
        // Collapse via size class alone so no viewport resize batch schedules a follow-up syncSplit
        // that reconciles UIKit back to the router's single-detail stack before assertions run.
        testWindow.traitOverrides.horizontalSizeClass = .compact
        testWindow.layoutIfNeeded()
        until("re-collapsed split settled after syncSplitBack append") {
            columns.controller.isCollapsed && columns.nested && !columns.adapting && appendedInSync
        }
        obs.invalidate()
        trackBookChanged = false
        XCTAssertNil(bookA.navigationItem.backAction,
                     "syncSplitBack must clear Exact backAction when d2 is appended during install KVO")
        XCTAssertFalse(bookChangedBackActions.contains(true),
                       "syncSplitBack must not dispatch .changed with stale Exact backAction after d2 append")
    }

    func testStackFrontOnlyMutationDuringPushPrepareRoutesKeepsIncomingRoutesProjected() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "navigation bar requires a hosted window scene") }
        let stub = RouteHatchBackStub()
        var detailBuiltCount = 0
        stub.onRoute = { event, controller, _ in
            guard event == .built, let vc = controller as? RouteController,
                  vc.node.props["testId"] == "route-detail" else { return }
            detailBuiltCount += 1
        }
        let (_, host, nav, detail) = try pushNavBackDetail(in: scene, natives: stub)
        let root = try XCTUnwrap(nav.stackRoutes.first as? RouteController)
        let nativePredecessor = UIViewController()
        nav.setViewControllers([nativePredecessor, root], animated: false)
        host.prepareRoutes([root], in: nav, replacesRoutes: true)
        XCTAssertTrue(root.pushed)

        // Reset detail so we can verify prepareRoutes([root, detail], in: nav) still projects & .built-hatches it.
        detailBuiltCount = 0
        detail.hatched = false
        detail.pushed = false
        detail.projectedSource = nil
        detail.projectedFaces = nil
        detail.projected = nil
        detail.projectedBackAction = nil
        detail.projectedHidesBack = nil
        detail.navigationItem.backAction = nil

        var removedFront = false
        let obs = root.navigationItem.observe(\.hidesBackButton, options: []) { _, _ in
            // Remove only the native predecessor from stackFront during root's hidesBackButton write.
            guard !removedFront else { return }
            removedFront = true
            nav.setViewControllers([root], animated: false)
        }
        root.projectedHidesBack = true
        host.prepareRoutes([root, detail], in: nav, replacesRoutes: true)
        obs.invalidate()

        XCTAssertTrue(removedFront)
        XCTAssertFalse(root.pushed, "removing native predecessor must clear root.pushed")
        XCTAssertTrue(detail.pushed, "stackFront-only mutation must not drop incoming detail route from projection")
        XCTAssertNotNil(detail.projectedSource, "incoming detail route must receive bar projection")
        XCTAssertEqual(detail.navigationItem.backAction?.identifier, NavigationHost.exactBackActionID)
        XCTAssertEqual(detailBuiltCount, 1, "incoming detail route must still receive .built hatch")
    }

    func testOscillatingHidesBackObserverExhaustingDeferBudgetStillProjectsHeaderAndItems() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "navigation bar requires a hosted window scene") }
        let stub = RouteHatchBackStub()
        var detailChangedCount = 0
        stub.onRoute = { event, controller, _ in
            guard event == .changed, let vc = controller as? RouteController,
                  vc.node.props["testId"] == "route-detail" else { return }
            detailChangedCount += 1
        }
        let (session, host, nav, detail) = try pushNavBackDetail(in: scene, natives: stub)
        let root = try XCTUnwrap(nav.stackRoutes.first as? RouteController)
        let backNode = try XCTUnwrap(node("back-detail"))

        let expectedTitle = try XCTUnwrap(detail.navigationItem.title)
        let expectedRightCount = detail.navigationItem.rightBarButtonItems?.count ?? 0
        detailChangedCount = 0
        detail.projectedSource = nil
        detail.projectedFaces = nil
        detail.navigationItem.title = nil
        detail.navigationItem.rightBarButtonItems = nil

        var flipDisabled = true
        var observerHits = 0
        let obs = detail.navigationItem.observe(\.hidesBackButton, options: []) { _, _ in
            observerHits += 1
            let setDisabled = flipDisabled
            flipDisabled.toggle()
            session.presenter.apply(wireBatch([
                ["op": "props", "id": Int(backNode.id),
                 "set": setDisabled ? ["disabled": "true"] : [:],
                 "clear": setDisabled ? [] : ["disabled"]],
            ]))
        }
        detail.projectedHidesBack = nil
        host.prepareRoutes([root, detail], in: nav)
        until("deferral budget exhausted and header projected") {
            detail.hidesBackDeferCount >= NavigationHost.hidesBackDeferLimit && detail.projectedSource != nil && detailChangedCount >= 1
        }
        obs.invalidate()

        XCTAssertGreaterThanOrEqual(observerHits, 8)
        XCTAssertEqual(detail.hidesBackDeferCount, NavigationHost.hidesBackDeferLimit)
        XCTAssertNotNil(detail.projectedSource, "exhausted defer budget must still project the route header")
        XCTAssertEqual(detail.navigationItem.title, expectedTitle,
                       "route title must be projected when defer budget is exhausted")
        XCTAssertEqual(detail.navigationItem.rightBarButtonItems?.count ?? 0, expectedRightCount,
                       "route bar items must be projected when defer budget is exhausted")
        XCTAssertGreaterThanOrEqual(detailChangedCount, 1, "route .changed hatch must run when defer budget is exhausted")
    }

    func testPostEpochDirectStackRevertAfterAppearanceChangedRestoresPushedBack() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "navigation bar requires a hosted window scene") }
        let (_, host, nav, detail) = try pushNavBackDetail(in: scene, natives: RouteHatchBackStub())
        let root = try XCTUnwrap(nav.stackRoutes.first as? RouteController)
        var mutated = false
        let obs = detail.navigationItem.observe(\.hidesBackButton, options: []) { _, _ in
            // Run once when detail's hidesBackButton write fires: shrink to [detail], refresh, then restore [root, detail].
            guard !mutated else { return }
            mutated = true
            nav.setViewControllers([detail], animated: false)
            host.appearanceChanged()
            nav.setViewControllers([root, detail], animated: false)
        }
        detail.projectedHidesBack = true
        host.prepareRoutes([root, detail], in: nav, replacesRoutes: true)
        obs.invalidate()

        XCTAssertTrue(mutated)
        XCTAssertEqual(nav.viewControllers.count, 2)
        XCTAssertTrue(nav.topViewController === detail)
        XCTAssertTrue(detail.pushed, "restored [root, detail] after nested appearanceChanged must keep detail.pushed == true")
        XCTAssertEqual(detail.projectedSource?.canGoBack, true,
                       "restored [root, detail] must project canGoBack == true")
        XCTAssertEqual(detail.navigationItem.backAction?.identifier, NavigationHost.exactBackActionID,
                       "restored [root, detail] must install Exact backAction")
        XCTAssertFalse(detail.navigationItem.hidesBackButton)
    }

    func testAppendingPreviouslyRootDetailDuringRootHidesBackObserverProjectsAddedDetail() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "navigation bar requires a hosted window scene") }
        let (_, host, nav, detail) = try pushNavBackDetail(in: scene, natives: RouteHatchBackStub())
        let root = try XCTUnwrap(nav.stackRoutes.first as? RouteController)

        // First project detail as a sole root so its cached state has pushed=false and backAction=nil.
        nav.setViewControllers([detail], animated: false)
        host.prepareRoutes([detail], in: nav, replacesRoutes: true)
        XCTAssertFalse(detail.pushed)
        XCTAssertNil(detail.navigationItem.backAction)

        // Now prepare [root] while root's hidesBackButton KVO appends detail back on top.
        nav.setViewControllers([root], animated: false)
        var appended = false
        let obs = root.navigationItem.observe(\.hidesBackButton, options: []) { _, _ in
            // Append detail once during root's hidesBackButton write.
            guard !appended else { return }
            appended = true
            nav.setViewControllers([root, detail], animated: false)
        }
        root.projectedHidesBack = true
        host.prepareRoutes([root], in: nav, replacesRoutes: true)
        obs.invalidate()

        XCTAssertTrue(appended)
        XCTAssertTrue(nav.topViewController === detail)
        XCTAssertTrue(detail.pushed, "detail appended during root's KVO must be projected as pushed")
        XCTAssertEqual(detail.projectedSource?.canGoBack, true,
                       "detail appended during root's KVO must update projectedSource.canGoBack")
        XCTAssertEqual(detail.navigationItem.backAction?.identifier, NavigationHost.exactBackActionID,
                       "detail appended during root's KVO must receive Exact backAction")
    }

    func testSyncSplitBackListRootRestoreNoneDuringD2InstallReconcilesD1AndHatchMutationResetsD2() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "split navigation bar requires a hosted window scene") }
        ExactGroupedLists.install()
        let compactFrame = scene.coordinateSpace.bounds
        let regularFrame = CGRect(x: 0, y: 0, width: 1100, height: 800)
        let stub = RouteHatchBackStub()
        var promoteD2OnD1Changed = false
        weak var splitColumns: SplitIOS?
        weak var weakD2: RouteController?
        stub.onRoute = { event, controller, _ in
            guard promoteD2OnD1Changed, event == .changed, let vc = controller as? RouteController,
                  vc.node.props["testId"] == "book-a", let cols = splitColumns, let d2 = weakD2 else { return }
            promoteD2OnD1Changed = false
            cols.detail.setViewControllers([d2], animated: false)
        }
        let session = try boot("SPLIT_BACK", in: scene, frame: compactFrame, horizontal: .compact, natives: stub)
        let host = session.presenter.navigationHost
        until("compact split root") { host.split?.controller.isCollapsed == true && !host.transitioning }
        let columns = try XCTUnwrap(host.split)
        splitColumns = columns

        session.presenter.press(try XCTUnwrap(node("row-a")).id)
        until("book-a pushed") {
            columns.detailRoutes.count == 1 && columns.nested && !columns.adapting && !host.transitioning
                && columns.detailRoutes.first?.node.props["testId"] == "book-a"
        }
        session.presenter.press(try XCTUnwrap(node("notes-a")).id)
        until("notes-a pushed over book-a") {
            columns.detailRoutes.count == 2 && columns.nested && !columns.adapting && !host.transitioning
                && columns.detailRoutes.last?.node.props["testId"] == "notes-page"
        }
        let d1 = try XCTUnwrap(columns.detailRoutes.first)
        let d2 = try XCTUnwrap(columns.detailRoutes.last)
        weakD2 = d2
        let listRoot = try XCTUnwrap(columns.list.stackRoutes.first as? RouteController)
        XCTAssertNil(d1.navigationItem.backAction)

        // 1. Replacing/marking list root with navigationSplitRestore="none" during d2's backAction install must reconcile d1.
        d2.projectedBackAction = nil
        d2.navigationItem.backAction = nil
        var mutatedListRoot = false
        let obs = d2.navigationItem.observe(\.backAction, options: [.new]) { item, _ in
            // Flip list root's navigationSplitRestore once when syncSplitBack installs d2's Exact backAction.
            guard !mutatedListRoot, item.backAction?.identifier == NavigationHost.exactBackActionID else { return }
            mutatedListRoot = true
            listRoot.node.props["navigationSplitRestore"] = "none"
        }
        host.syncSplitBack(columns)
        obs.invalidate()
        XCTAssertTrue(mutatedListRoot)
        XCTAssertTrue(host.routerOwnsBack(at: 0, in: columns))
        XCTAssertEqual(d1.navigationItem.backAction?.identifier, NavigationHost.exactBackActionID,
                       "syncSplitBack must re-prepare d1 when d2's KVO flips list root ownership")

        // 2. Promoting d2 to sole expanded split root inside d1's .changed hatch must reconcile d2 as index 0.
        listRoot.node.props.removeValue(forKey: "navigationSplitRestore")
        let testWindow = try XCTUnwrap(window)
        resizeSplitWindow(testWindow, frame: regularFrame, horizontal: .regular)
        until("expanded split with [d1, d2]") {
            !columns.controller.isCollapsed && !columns.nested && !columns.adapting && !host.splitRecordsPending
        }
        // Clear d1's projectedBackAction and install Exact Back on d1 so syncSplitBack clears it and runs d1's .changed hatch.
        d1.projectedBackAction = ProjectedBackAction(allowed: true, active: true, overriddenByHatch: false,
                                                     exactAction: d1.installExactBackAction(ExactBackAction(title: "") { _ in }).installed)
        d1.projected = nil
        promoteD2OnD1Changed = true
        host.syncSplitBack(columns)
        XCTAssertFalse(promoteD2OnD1Changed, "d1 .changed hatch must have promoted d2")
        XCTAssertEqual(columns.detailRoutes.count, 1)
        XCTAssertTrue(columns.detailRoutes.first === d2)
        XCTAssertTrue(d2.expandedSplitRoot, "d2 promoted to index 0 of expanded split during d1 hatch must set expandedSplitRoot")
        XCTAssertNil(d2.navigationItem.backAction, "d2 promoted to expanded split root must clear Exact backAction")
    }

    func testFiniteFortyChangeHidesBackObserverConvergesConsistentBackBeforeHatch() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "navigation bar requires a hosted window scene") }
        let stub = RouteHatchBackStub()
        var hatchSnapshots: [(canGoBack: Bool?, hides: Bool, hasAction: Bool)] = []
        stub.onRoute = { event, controller, _ in
            guard event == .changed, let vc = controller as? RouteController,
                  vc.node.props["testId"] == "route-detail" else { return }
            hatchSnapshots.append((vc.projectedSource?.canGoBack, vc.navigationItem.hidesBackButton, vc.navigationItem.backAction != nil))
        }
        let (session, host, nav, detail) = try pushNavBackDetail(in: scene, natives: stub)
        let root = try XCTUnwrap(nav.stackRoutes.first as? RouteController)
        let backNode = try XCTUnwrap(node("back-detail"))
        // Start with Back disabled while UIKit still shows Back so pass 1 writes hidesBackButton = true
        // and pass 40 (5 turns x 8 passes) flips back to disabled (canGoBack == false) while UIKit holds false.
        session.presenter.apply(wireBatch([
            ["op": "props", "id": Int(backNode.id), "set": ["disabled": "true"], "clear": []],
        ]))
        detail.navigationItem.hidesBackButton = false
        hatchSnapshots.removeAll()
        detail.projectedSource = nil
        detail.projectedHidesBack = nil
        var changes = 0
        let obs = detail.navigationItem.observe(\.hidesBackButton, options: []) { _, _ in
            guard changes < 40 else { return }
            changes += 1
            let setDisabled = (changes % 2 == 0)
            session.presenter.apply(wireBatch([
                ["op": "props", "id": Int(backNode.id),
                 "set": setDisabled ? ["disabled": "true"] : [:],
                 "clear": setDisabled ? [] : ["disabled"]],
            ]))
        }
        host.prepareRoutes([root, detail], in: nav)
        until("finite 40-change hidesBackButton observer converged") {
            changes == 40 && !hatchSnapshots.isEmpty && detail.projectedSource?.canGoBack == false
        }
        obs.invalidate()
        XCTAssertEqual(changes, 40)
        XCTAssertEqual(detail.hidesBackDeferCount, 0, "converged finite observer must reset hidesBackDeferCount")
        XCTAssertTrue(detail.navigationItem.hidesBackButton, "converged Back must be hidden when disabled")
        XCTAssertNil(detail.navigationItem.backAction, "converged Back must clear Exact backAction when disabled")
        let last = try XCTUnwrap(hatchSnapshots.last)
        XCTAssertEqual(last.canGoBack, false)
        XCTAssertTrue(last.hides, ".changed hatch must observe hidesBackButton == true after 40-change convergence")
        XCTAssertFalse(last.hasAction, ".changed hatch must observe backAction == nil after 40-change convergence")
    }

    func testAppearanceChangedSplitRootRestoreNoneAndProjectBackKVOAppend() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "split bar requires a hosted window scene") }
        let compactFrame = CGRect(x: 0, y: 0, width: 402, height: 874)
        let session = try boot("SPLIT_BACK", in: scene, frame: compactFrame, horizontal: .compact, natives: nil)
        let host = session.presenter.navigationHost
        until("compact split root") { host.split?.controller.isCollapsed == true && !host.transitioning }
        let columns = try XCTUnwrap(host.split)
        session.presenter.press(try XCTUnwrap(node("row-a")).id)
        until("book-a pushed") { columns.detailRoutes.count == 1 && columns.nested && !columns.adapting && !host.transitioning }
        session.presenter.press(try XCTUnwrap(node("notes-a")).id)
        until("notes-a pushed") { columns.detailRoutes.count == 2 && columns.nested && !columns.adapting && !host.transitioning }
        let d1 = try XCTUnwrap(columns.detailRoutes.first)
        let d2 = try XCTUnwrap(columns.detailRoutes.last)
        let listRoot = try XCTUnwrap(columns.list.stackRoutes.first as? RouteController)

        // 1. Flipping listRoot navigationSplitRestore="none" during d2's backAction install inside appearanceChanged() must reconcile d1.
        d2.projectedBackAction = nil
        d2.navigationItem.backAction = nil
        var flipped = false
        let obs1 = d2.navigationItem.observe(\.backAction, options: [.new]) { item, _ in
            guard !flipped, item.backAction?.identifier == NavigationHost.exactBackActionID else { return }
            flipped = true
            listRoot.node.props["navigationSplitRestore"] = "none"
        }
        host.appearanceChanged()
        obs1.invalidate()
        XCTAssertTrue(flipped)
        XCTAssertTrue(host.routerOwnsBack(at: 0, in: columns))
        XCTAssertEqual(d1.projectedBackAction?.active, true)
        XCTAssertEqual(d1.navigationItem.backAction?.identifier, NavigationHost.exactBackActionID,
                       "appearanceChanged/prepareRoutes must revisit d1 when d2 KVO flips root ownership")

        // 2. With hatchesConnected == false and unchanged d1.projectedSource, appending d2 inside projectBack's backButtonTitle KVO must project d2.
        columns.detail.setViewControllers([d1], animated: false)
        d2.pushed = false
        d2.projectedSource = nil
        d2.projectedBackAction = nil
        d2.navigationItem.backAction = nil
        d1.navigationItem.backButtonTitle = "StaleBackTitle"
        var appended = false
        let obs2 = d1.navigationItem.observe(\.backButtonTitle, options: []) { _, _ in
            guard !appended else { return }
            appended = true
            columns.detail.setViewControllers([d1, d2], animated: false)
        }
        host.prepareRoutes([d1], in: columns.detail, splitListRoot: listRoot)
        obs2.invalidate()
        XCTAssertTrue(appended, "projectBack backButtonTitle KVO must fire")
        XCTAssertTrue(d2.pushed, "appended d2 must become pushed without hatches connected")
        XCTAssertNotNil(d2.projectedSource, "appended d2 must be projected on follow-up sweep")
        XCTAssertEqual(d2.navigationItem.backAction?.identifier, NavigationHost.exactBackActionID,
                       "appended d2 must receive Exact backAction")
    }
}
#endif
