#if os(iOS)
import UIKit
import XCTest
@testable import ExactKit
@testable import ExactNavigation

/// Regression tests for nested `prepareRoutes` sweeps, zero-size hosted readout invalidation,
/// deferred search hatches, `searchField` placement and attach/detach ownership,
/// same-title/same-identifier `backAction` wrapper detection, and direct stack mutation guards.
final class NavigationRouteHatchReentryIOSTests: XCTestCase {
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

    private func boot(_ fixture: String, in scene: UIWindowScene, frame: CGRect,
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

    func testHostedReadoutZeroSizeDuringProjectionIsRemovedAndNotSwallowed() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "navigation bar requires a hosted window scene") }
        let stub = RouteHatchBackStub()
        let (session, host, nav, detail) = try pushNavBackDetail(in: scene, natives: stub)
        let root = try XCTUnwrap(nav.stackRoutes.first as? RouteController)
        let header = try XCTUnwrap(HeaderShape.bar(of: detail.node)?.header)
        let existingKids = (host.logicalChildren[header.id] ?? header.authoredChildNodes.map(\.id)).map(Int.init)
        let readoutID = 980_201, readoutTextID = 980_202, trailingBtnID = 980_203, trailingTextID = 980_204
        session.presenter.apply(wireBatch([
            ["op": "create", "id": readoutID, "kind": "view", "props": ["accessibilityRole": "status", "testId": "lead-zero"], "style": ["width": 60, "height": 22]],
            ["op": "create", "id": readoutTextID, "kind": "text", "props": ["text": "OK"]],
            ["op": "children", "id": readoutID, "ids": [readoutTextID]],
            ["op": "create", "id": trailingBtnID, "kind": "button", "props": ["testId": "trail-act"], "handlers": ["press"]],
            ["op": "create", "id": trailingTextID, "kind": "text", "props": ["text": "Act"]],
            ["op": "children", "id": trailingBtnID, "ids": [trailingTextID]],
            ["op": "children", "id": Int(header.id), "ids": [readoutID] + existingKids + [trailingBtnID]],
        ]))
        session.presenter.apply(wireBatch([["op": "frame", "id": readoutID, "x": 0.0, "y": 0.0, "w": 60.0, "h": 22.0]]))
        until("leading readout and trailing button installed") {
            (detail.navigationItem.leftBarButtonItems?.first?.customView as? HostedItemView) != nil
                && detail.barItemsMade[UInt32(trailingBtnID)] != nil
        }
        let trailingItem = try XCTUnwrap(detail.barItemsMade[UInt32(trailingBtnID)]?.bar)
        XCTAssertEqual(trailingItem.title, "Act")
        // Force a full projection (change trailing title + disabled) while an isEnabled observer shrinks the leading readout to 0x0.
        var shrank = false
        let obs = trailingItem.observe(\.isEnabled, options: [.new]) { _, _ in
            guard !shrank else { return }
            shrank = true
            session.presenter.apply(wireBatch([["op": "frame", "id": readoutID, "x": 0.0, "y": 0.0, "w": 0.0, "h": 0.0]]))
        }
        session.presenter.apply(wireBatch([
            ["op": "props", "id": trailingTextID, "set": ["text": "Act2"], "clear": []],
            ["op": "props", "id": trailingBtnID, "set": ["disabled": "true"], "clear": []],
        ]))
        detail.projectedSource = nil
        detail.projectedFaces = nil
        host.prepareRoutes([root, detail], in: nav)
        obs.invalidate()
        RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.05))
        host.appearanceChanged()
        XCTAssertTrue(shrank)
        let leftHasHosted = (detail.navigationItem.leftBarButtonItems ?? []).contains { $0.customView is HostedItemView }
        XCTAssertFalse(leftHasHosted, "zero-size leading hosted readout invalidated during full projection must be removed from leftBarButtonItems")
    }

    func testNestedSameSourceInFlightAbortStillRunsTitleInkAndRouteHatch() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "navigation bar requires a hosted window scene") }
        let stub = RouteHatchBackStub()
        let (session, host, nav, detail) = try pushNavBackDetail(in: scene, natives: stub)
        let root = try XCTUnwrap(nav.stackRoutes.first as? RouteController)
        let header = try XCTUnwrap(HeaderShape.bar(of: detail.node)?.header)
        let heading = try XCTUnwrap(header.authoredChildNodes.first { $0.isHeading })

        var hatchedTitles: [String] = []
        var firedStep2Reentry = false
        var obs: NSKeyValueObservation?
        stub.onRoute = { event, controller, _ in
            guard event == .changed, let vc = controller as? RouteController, vc === detail else { return }
            hatchedTitles.append(vc.navigationItem.title ?? "")
            guard vc.navigationItem.title == "Step1" else { return }
            obs = detail.navigationItem.observe(\.title, options: [.new]) { _, _ in
                guard !firedStep2Reentry, detail.navigationItem.title == "Step2" else { return }
                firedStep2Reentry = true
                host.appearanceChanged()
            }
            session.presenter.apply(wireBatch([
                ["op": "props", "id": Int(heading.id), "set": ["text": "Step2"], "clear": []],
                ["op": "props", "id": Int(detail.node.id), "set": ["navigationBar": "transparent"], "clear": []],
            ]))
            host.appearanceChanged()
        }
        session.presenter.apply(wireBatch([
            ["op": "props", "id": Int(heading.id), "set": ["text": "Step1"], "clear": []],
        ]))
        detail.projectedSource = nil
        detail.projectedFaces = nil
        detail.projected = nil
        host.prepareRoutes([root, detail], in: nav)
        obs?.invalidate()
        stub.onRoute = nil
        XCTAssertTrue(firedStep2Reentry)
        XCTAssertEqual(detail.navigationItem.title, "Step2")
        XCTAssertEqual(detail.projectedSource?.title, "Step2")
        XCTAssertEqual(detail.projected?.bar.title, "Step2", "authoritative sweep must retry and hatch Step2 after nested inFlight abort")
        XCTAssertTrue(hatchedTitles.contains("Step2"), "routeHatch(.changed) must fire for Step2 (\(hatchedTitles))")
        XCTAssertNotNil(detail.navigationItem.scrollEdgeAppearance, "titleInk must run for transparent Step2 after nested inFlight abort")
    }

    func testKeptBarButtonTitleObserverPreservesNestedTitleEnabledAndTestId() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "navigation bar requires a hosted window scene") }
        let stub = RouteHatchBackStub()
        let (session, host, nav, detail) = try pushNavBackDetail(in: scene, natives: stub)
        let root = try XCTUnwrap(nav.stackRoutes.first as? RouteController)
        let header = try XCTUnwrap(HeaderShape.bar(of: detail.node)?.header)
        let existingKids = (host.logicalChildren[header.id] ?? header.authoredChildNodes.map(\.id)).map(Int.init)
        let btnID = 980_301, btnTextID = 980_302
        session.presenter.apply(wireBatch([
            ["op": "create", "id": btnID, "kind": "button", "props": ["testId": "edit-id"], "handlers": ["press"]],
            ["op": "create", "id": btnTextID, "kind": "text", "props": ["text": "Edit"]],
            ["op": "children", "id": btnID, "ids": [btnTextID]],
            ["op": "children", "id": Int(header.id), "ids": existingKids + [btnID]],
        ]))
        let kept = try XCTUnwrap(detail.barItemsMade[UInt32(btnID)]?.bar)
        XCTAssertEqual(kept.title, "Edit")
        var reentered = false
        let obs = kept.observe(\.title, options: [.new]) { _, _ in
            guard !reentered else { return }
            reentered = true
            session.presenter.apply(wireBatch([
                ["op": "props", "id": btnTextID, "set": ["text": "Done"], "clear": []],
                ["op": "props", "id": btnID, "set": ["testId": "done-id"], "clear": ["disabled"]],
            ]))
            host.prepareRoutes([root, detail], in: nav)
        }
        session.presenter.apply(wireBatch([
            ["op": "props", "id": btnTextID, "set": ["text": "Save"], "clear": []],
            ["op": "props", "id": btnID, "set": ["disabled": "true", "testId": "save-id"], "clear": []],
        ]))
        detail.projectedSource = nil
        detail.projectedFaces = nil
        host.prepareRoutes([root, detail], in: nav)
        obs.invalidate()
        XCTAssertTrue(reentered, "title observer must run")
        XCTAssertEqual(kept.title, "Done", "nested title must survive outer kept-item write")
        XCTAssertTrue(kept.isEnabled, "nested enabled state must survive stale outer configure")
        XCTAssertEqual(kept.accessibilityIdentifier, "done-id", "nested testId must survive stale outer configure")
        endCurrentSession()
    }

    func testDeferredSearchHatchOnIncomingRouteAndSearchRetireGuardsPlacement() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "navigation bar requires a hosted window scene") }

        // 1. Incoming route with a header search field defers routeHatch until searchController assignment commits.
        do {
            let stub = RouteHatchBackStub()
            let (session, host, nav, detail) = try pushNavBackDetail(in: scene, natives: stub)
            let root = try XCTUnwrap(nav.stackRoutes.first as? RouteController)
            let header = try XCTUnwrap(HeaderShape.bar(of: detail.node)?.header)
            let existingKids = (host.logicalChildren[header.id] ?? header.authoredChildNodes.map(\.id)).map(Int.init)
            let nav2 = host.makeNavigation(first: nil)
            let searchID = 980_399
            session.presenter.apply(wireBatch([
                ["op": "create", "id": searchID, "kind": "input", "props": ["type": "search", "placeholder": "Find"]],
                ["op": "children", "id": Int(header.id), "ids": existingKids + [searchID]],
            ]))
            detail.detachSearch()
            detail.projected = nil
            var hatchesOnNav2 = 0
            var hatchesInsideSearchWrite = -1
            var priorRan = false
            stub.onRoute = { event, controller, _ in
                guard event == .changed, controller === detail,
                      detail.projected?.navigation == ObjectIdentifier(nav2) else { return }
                hatchesOnNav2 += 1
            }
            let obs = detail.navigationItem.observe(\.searchController, options: [.prior]) { _, change in
                guard change.isPrior, !priorRan else { return }
                priorRan = true
                host.prepareRoutes([root, detail], in: nav2)
                hatchesInsideSearchWrite = hatchesOnNav2
            }
            host.prepareRoutes([root, detail], in: nav2, replacesRoutes: true)
            obs.invalidate()
            stub.onRoute = nil
            XCTAssertTrue(priorRan, ".prior searchController observer must have triggered during incoming prepare")
            XCTAssertEqual(hatchesInsideSearchWrite, 0, "incoming routeHatch must be deferred while searchController write is in flight")
            XCTAssertEqual(hatchesOnNav2, 1, "deferred incoming routeHatch must flush exactly once after searchController commits")
            host.retireStack(nav2)
            _ = session
            endCurrentSession()
        }

        // 2. searchController observer retiring stack and choosing .automatic must not be overwritten with .integratedButton.
        if #available(iOS 26.0, *) {
            let stub = RouteHatchBackStub()
            let (session, host, nav, detail) = try pushNavBackDetail(in: scene, natives: stub)
            let header = try XCTUnwrap(HeaderShape.bar(of: detail.node)?.header)
            let existingKids = (host.logicalChildren[header.id] ?? header.authoredChildNodes.map(\.id)).map(Int.init)
            let searchID = 980_401
            var retiredInSearch = false
            let obs = detail.navigationItem.observe(\.searchController, options: []) { _, _ in
                guard !retiredInSearch else { return }
                retiredInSearch = true
                if host.primaryNavigation === nav { host.primaryNavigation = nil }
                host.tabStacks.removeValue(forKey: host.tabPanels[1])
                host.retireStack(nav)
                detail.navigationItem.preferredSearchBarPlacement = .automatic
            }
            session.presenter.apply(wireBatch([
                ["op": "create", "id": searchID, "kind": "input", "props": ["type": "search", "placeholder": "Find", "searchStyle": "minimized"]],
                ["op": "children", "id": Int(header.id), "ids": existingKids + [searchID]],
            ]))
            obs.invalidate()
            XCTAssertTrue(retiredInSearch)
            XCTAssertEqual(detail.navigationItem.preferredSearchBarPlacement, .automatic,
                           "searchField must not write .integratedButton after searchController observer retired the stack")
            endCurrentSession()
        }
    }

    func testHatchOwnedSearchControllerPreservedAcrossBarVisibilityAndFieldReplacement() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "searchController ownership requires a hosted window scene") }
        let stub = RouteHatchBackStub()
        let (session, host, nav, detail) = try pushNavBackDetail(in: scene, natives: stub)
        let root = try XCTUnwrap(nav.stackRoutes.first as? RouteController)
        let header = try XCTUnwrap(HeaderShape.bar(of: detail.node)?.header)
        let baseKids = (host.logicalChildren[header.id] ?? header.authoredChildNodes.map(\.id)).map(Int.init)
        let custom = UISearchController(searchResultsController: nil)
        var installedCustom = false
        stub.onRoute = { _, controller, _ in
            guard controller === detail, !installedCustom, detail.search != nil else { return }
            installedCustom = true
            detail.navigationItem.searchController = custom
        }
        // 1. Attach first search field, hatch installs custom searchController.
        let search1 = 984001
        session.presenter.apply(wireBatch([
            ["op": "create", "id": search1, "kind": "input", "props": ["type": "search", "placeholder": "Find"]],
            ["op": "children", "id": Int(header.id), "ids": baseKids + [search1]],
        ]))
        host.prepareRoutes([root, detail], in: nav)
        XCTAssertTrue(installedCustom)
        XCTAssertTrue(detail.navigationItem.searchController === custom)

        // 2. Hide navigation bar, then restore it: custom searchController must survive both transitions.
        session.presenter.apply(wireBatch([
            ["op": "props", "id": Int(detail.node.id), "set": ["navigationBar": "none"], "clear": []],
        ]))
        host.prepareRoutes([root, detail], in: nav)
        XCTAssertTrue(detail.navigationItem.searchController === custom,
                      "hiding navigation bar must preserve hatch-owned searchController")
        session.presenter.apply(wireBatch([
            ["op": "props", "id": Int(detail.node.id), "set": [:], "clear": ["navigationBar"]],
        ]))
        host.prepareRoutes([root, detail], in: nav)
        XCTAssertTrue(detail.navigationItem.searchController === custom,
                      "restoring navigation bar must not overwrite hatch-owned searchController")

        // 3. Replace the authored search field with a new node: custom searchController must remain intact.
        let search2 = 984002
        session.presenter.apply(wireBatch([
            ["op": "create", "id": search2, "kind": "input", "props": ["type": "search", "placeholder": "Filter"]],
            ["op": "children", "id": Int(header.id), "ids": baseKids + [search2]],
        ]))
        host.prepareRoutes([root, detail], in: nav)
        XCTAssertTrue(detail.navigationItem.searchController === custom,
                      "replacing authored search field must not overwrite hatch-owned searchController")
        endCurrentSession()
    }

    func testSearchFieldRemovedMidAttachDoesNotStrandController() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "searchController mid-attach removal requires a hosted window scene") }
        let stub = RouteHatchBackStub()
        let (session, host, nav, detail) = try pushNavBackDetail(in: scene, natives: stub)
        let root = try XCTUnwrap(nav.stackRoutes.first as? RouteController)
        let header = try XCTUnwrap(HeaderShape.bar(of: detail.node)?.header)
        let baseKids = (host.logicalChildren[header.id] ?? header.authoredChildNodes.map(\.id)).map(Int.init)
        let searchID = 984003
        var removedMidAttach = false
        let obs = detail.navigationItem.observe(\.searchController, options: [.prior]) { _, change in
            guard change.isPrior, !removedMidAttach else { return }
            removedMidAttach = true
            session.presenter.apply(wireBatch([["op": "children", "id": Int(header.id), "ids": baseKids]]))
            host.prepareRoutes([root, detail], in: nav)
        }
        session.presenter.apply(wireBatch([
            ["op": "create", "id": searchID, "kind": "input", "props": ["type": "search", "placeholder": "Find"]],
            ["op": "children", "id": Int(header.id), "ids": baseKids + [searchID]],
        ]))
        obs.invalidate()
        XCTAssertTrue(removedMidAttach)
        XCTAssertNil(detail.search)
        XCTAssertNil(detail.navigationItem.searchController,
                     "removing a search field during attachment must clear Exact's retired searchController")
        endCurrentSession()
    }

    func testDirectNavMutationInsideDetailHatchDropsStaleDeferredReplay() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "navigation bar requires a hosted window scene") }
        let stub = RouteHatchBackStub()
        let (session, host, nav, detail) = try pushNavBackDetail(in: scene, natives: stub)
        let root = try XCTUnwrap(nav.stackRoutes.first as? RouteController)
        var rootChangedAfterRemoval = 0
        var installedDetailOnly = false
        defer { stub.onRoute = nil }
        stub.onRoute = { event, controller, _ in
            guard let vc = controller as? RouteController else { return }
            if vc === detail, !installedDetailOnly {
                installedDetailOnly = true
                nav.setViewControllers([detail], animated: false)
            } else if vc === root, installedDetailOnly, event == .changed {
                rootChangedAfterRemoval += 1
            }
        }
        var ranPrior = false
        let obs = root.navigationItem.observe(\.backAction, options: [.prior]) { _, change in
            guard change.isPrior, !ranPrior else { return }
            ranPrior = true
            detail.projected = nil
            host.prepareRoutes([root, detail], in: nav, replacesRoutes: true)
        }
        root.navigationItem.backAction = UIAction(title: "Trigger") { _ in }
        obs.invalidate()
        XCTAssertTrue(ranPrior)
        XCTAssertTrue(installedDetailOnly)
        XCTAssertEqual(nav.viewControllers.count, 1)
        XCTAssertTrue(nav.topViewController === detail)
        XCTAssertEqual(rootChangedAfterRemoval, 0, "removed root must not receive a stale .changed hatch from deferred replay")
        XCTAssertFalse(detail.pushed, "sole remaining controller must not be marked pushed=true by stale deferred replay")
        _ = session
    }

    func testSearchFieldPlacementRetireAndSearchControllerKVOStaySynced() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "navigation bar requires a hosted window scene") }
        // 1. Retiring stack during searchBarPlacementAllowsExternalIntegration observer must not overwrite native searchController.
        if #available(iOS 26.0, *) {
            let stub = RouteHatchBackStub()
            let (session, host, nav, detail) = try pushNavBackDetail(in: scene, natives: stub)
            let header = try XCTUnwrap(HeaderShape.bar(of: detail.node)?.header)
            let existingKids = (host.logicalChildren[header.id] ?? header.authoredChildNodes.map(\.id)).map(Int.init)
            let searchID = 981_201
            let nativeSC = UISearchController(searchResultsController: nil)
            var retiredInPlacement = false
            let obs = detail.navigationItem.observe(\.searchBarPlacementAllowsExternalIntegration, options: []) { _, _ in
                guard !retiredInPlacement else { return }
                retiredInPlacement = true
                if host.primaryNavigation === nav { host.primaryNavigation = nil }
                host.tabStacks.removeValue(forKey: host.tabPanels[1])
                host.retireStack(nav)
                detail.navigationItem.searchController = nativeSC
            }
            session.presenter.apply(wireBatch([
                ["op": "create", "id": searchID, "kind": "input", "props": ["type": "search", "placeholder": "Find"]],
                ["op": "children", "id": Int(header.id), "ids": existingKids + [searchID]],
            ]))
            obs.invalidate()
            XCTAssertTrue(retiredInPlacement)
            XCTAssertTrue(detail.navigationItem.searchController === nativeSC,
                          "searchField must stop before assigning searchController when placement observer retired stack")
            endCurrentSession()
        }
        // 2. .prior searchController observer calling prepareRoutes during attach and detachSearch() keeps route.search synced.
        do {
            let stub = RouteHatchBackStub()
            let (session, host, nav, detail) = try pushNavBackDetail(in: scene, natives: stub)
            let root = try XCTUnwrap(nav.stackRoutes.first as? RouteController)
            let header = try XCTUnwrap(HeaderShape.bar(of: detail.node)?.header)
            let existingKids = (host.logicalChildren[header.id] ?? header.authoredChildNodes.map(\.id)).map(Int.init)
            let searchID = 981_211
            var attachReentries = 0
            let attachObs = detail.navigationItem.observe(\.searchController, options: [.prior]) { _, change in
                guard change.isPrior, attachReentries < 16 else { return }
                attachReentries += 1
                host.prepareRoutes([root, detail], in: nav)
            }
            session.presenter.apply(wireBatch([
                ["op": "create", "id": searchID, "kind": "input", "props": ["type": "search", "placeholder": "Find"]],
                ["op": "children", "id": Int(header.id), "ids": existingKids + [searchID]],
            ]))
            attachObs.invalidate()
            XCTAssertGreaterThan(attachReentries, 0)
            XCTAssertLessThan(attachReentries, 8, "unchanged .prior refresh must coalesce without deep synchronous recursion")
            let attached = try XCTUnwrap(detail.search)
            XCTAssertTrue(detail.navigationItem.searchController === attached.controller,
                          "attach .prior reentry must keep navigationItem.searchController identical to route.search.controller")
            XCTAssertTrue(detail.definesPresentationContext,
                          "recovered searchField attach must still set definesPresentationContext")
            // Custom routeHatch searchController override must survive subsequent unchanged prepareRoutes.
            let customSC = UISearchController(searchResultsController: nil)
            detail.navigationItem.searchController = customSC
            host.prepareRoutes([root, detail], in: nav)
            XCTAssertTrue(detail.navigationItem.searchController === customSC,
                          "unchanged prepareRoutes must preserve hatch-installed navigationItem.searchController")
            // Restore Exact's searchController so detachSearch() clears it and verifies post-set observer hatch override preservation.
            detail.navigationItem.searchController = attached.controller
            let hatchAfterDetachSC = UISearchController(searchResultsController: nil)
            var detachReentered = false
            let detachObs = detail.navigationItem.observe(\.searchController, options: [.new]) { _, _ in
                guard !detachReentered else { return }
                detachReentered = true
                host.prepareRoutes([root, detail], in: nav)
                detail.navigationItem.searchController = hatchAfterDetachSC
            }
            detail.detachSearch()
            detachObs.invalidate()
            XCTAssertTrue(detachReentered)
            XCTAssertNotNil(detail.search, "detachSearch() must not wipe replacement search attached in observer")
            XCTAssertTrue(detail.navigationItem.searchController === hatchAfterDetachSC,
                          "detachSearch() must preserve custom searchController installed by replacement observer/hatch")
            endCurrentSession()
        }
    }

    func testSearchPlacementReentryDefersHatchAndPreservesCustomSearchController() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "navigation bar requires a hosted window scene") }
        // 1. iOS 26 searchBarPlacementAllowsExternalIntegration re-entry calling prepareRoutes
        // defers routeHatch until c.search attaches and preserves the hatch's custom searchController.
        if #available(iOS 26.0, *) {
            let stub = RouteHatchBackStub()
            let (session, host, nav, detail) = try pushNavBackDetail(in: scene, natives: stub)
            let root = try XCTUnwrap(nav.stackRoutes.first as? RouteController)
            let header = try XCTUnwrap(HeaderShape.bar(of: detail.node)?.header)
            let existingKids = (host.logicalChildren[header.id] ?? header.authoredChildNodes.map(\.id)).map(Int.init)
            let searchID = 983_101
            let customPlacementSC = UISearchController(searchResultsController: nil)
            var hatchCount = 0
            var hatchSawSearch = false
            stub.onRoute = { event, controller, _ in
                guard event == .changed, controller === detail else { return }
                hatchCount += 1
                if detail.search != nil {
                    hatchSawSearch = true
                    detail.navigationItem.searchController = customPlacementSC
                }
            }
            var placementCalls = 0
            let obs = detail.navigationItem.observe(\.searchBarPlacementAllowsExternalIntegration, options: [.prior]) { _, change in
                guard change.isPrior, placementCalls < 12 else { return }
                placementCalls += 1
                host.prepareRoutes([root, detail], in: nav)
            }
            session.presenter.apply(wireBatch([
                ["op": "create", "id": searchID, "kind": "input", "props": ["type": "search", "placeholder": "Find"]],
                ["op": "children", "id": Int(header.id), "ids": existingKids + [searchID]],
            ]))
            obs.invalidate()
            stub.onRoute = nil
            XCTAssertGreaterThan(placementCalls, 0)
            XCTAssertLessThan(placementCalls, 6, "placement refresh must coalesce without deep nested placement writes")
            XCTAssertNotNil(detail.search)
            XCTAssertEqual(hatchCount, 1, "routeHatch must be deferred until c.search finishes attaching")
            XCTAssertTrue(hatchSawSearch, "routeHatch must run only after c.search is attached")
            XCTAssertTrue(detail.navigationItem.searchController === customPlacementSC,
                          "outer searchField must not overwrite routeHatch's custom searchController after placement re-entry")
            _ = session
            endCurrentSession()
        }
        // 2. searchController observer calling prepareRoutes defers routeHatch until outer setter commits on attach & detach.
        do {
            let stub = RouteHatchBackStub()
            let (session, host, nav, detail) = try pushNavBackDetail(in: scene, natives: stub)
            let root = try XCTUnwrap(nav.stackRoutes.first as? RouteController)
            let header = try XCTUnwrap(HeaderShape.bar(of: detail.node)?.header)
            let existingKids = (host.logicalChildren[header.id] ?? header.authoredChildNodes.map(\.id)).map(Int.init)
            let searchID = 983_201
            let customAttachSC = UISearchController(searchResultsController: nil)
            var installCustomOnAttach = true
            stub.onRoute = { _, controller, _ in
                if controller === detail, installCustomOnAttach {
                    installCustomOnAttach = false
                    detail.navigationItem.searchController = customAttachSC
                }
            }
            var attachPriorHit = false
            let attachObs = detail.navigationItem.observe(\.searchController, options: [.prior]) { _, change in
                guard change.isPrior, !attachPriorHit else { return }
                attachPriorHit = true
                host.prepareRoutes([root, detail], in: nav)
            }
            session.presenter.apply(wireBatch([
                ["op": "create", "id": searchID, "kind": "input", "props": ["type": "search", "placeholder": "Find"]],
                ["op": "children", "id": Int(header.id), "ids": existingKids + [searchID]],
            ]))
            attachObs.invalidate()
            XCTAssertTrue(attachPriorHit)
            XCTAssertTrue(detail.navigationItem.searchController === customAttachSC,
                          "routeHatch custom searchController must run after outer attach setter commits")
            // Restore Exact's searchController, then remove search field while observer calls prepareRoutes.
            let exactSC = try XCTUnwrap(detail.search?.controller)
            detail.navigationItem.searchController = exactSC
            let customDetachSC = UISearchController(searchResultsController: nil)
            var installCustomOnDetach = true
            stub.onRoute = { _, controller, _ in
                if controller === detail, installCustomOnDetach {
                    installCustomOnDetach = false
                    detail.navigationItem.searchController = customDetachSC
                }
            }
            var detachPriorHit = false
            let detachObs = detail.navigationItem.observe(\.searchController, options: [.prior]) { _, change in
                guard change.isPrior, !detachPriorHit else { return }
                detachPriorHit = true
                host.prepareRoutes([root, detail], in: nav)
            }
            session.presenter.apply(wireBatch([
                ["op": "children", "id": Int(header.id), "ids": existingKids],
            ]))
            detachObs.invalidate()
            stub.onRoute = nil
            XCTAssertTrue(detachPriorHit)
            XCTAssertTrue(detail.navigationItem.searchController === customDetachSC,
                          "routeHatch custom searchController must run after outer detach setter commits")
            _ = session
            endCurrentSession()
        }
        // 3. accessibilityValue post-set observer updating kept button preserves newest accessibilityLabel.
        do {
            let stub = RouteHatchBackStub()
            let (session, host, nav, detail) = try pushNavBackDetail(in: scene, natives: stub)
            let root = try XCTUnwrap(nav.stackRoutes.first as? RouteController)
            let header = try XCTUnwrap(HeaderShape.bar(of: detail.node)?.header)
            let existingKids = (host.logicalChildren[header.id] ?? header.authoredChildNodes.map(\.id)).map(Int.init)
            let btnID = 983_301, textID = 983_302
            session.presenter.apply(wireBatch([
                ["op": "create", "id": textID, "kind": "text", "props": ["text": "Initial"]],
                ["op": "create", "id": btnID, "kind": "button", "props": ["testId": "val-btn", "ariaPressed": "false"], "handlers": ["press"]],
                ["op": "children", "id": btnID, "ids": [textID]],
                ["op": "children", "id": Int(header.id), "ids": existingKids + [btnID]],
            ]))
            host.prepareRoutes([root, detail], in: nav)
            let item = try XCTUnwrap(detail.barItemsMade[UInt32(btnID)]?.bar)
            var valReentered = false
            let valObs = item.observe(\.accessibilityValue, options: [.new]) { _, _ in
                guard !valReentered else { return }
                valReentered = true
                session.presenter.apply(wireBatch([
                    ["op": "props", "id": textID, "set": ["text": "Newest"]],
                    ["op": "props", "id": btnID, "set": ["ariaPressed": "true"]],
                ]))
                host.prepareRoutes([root, detail], in: nav)
            }
            session.presenter.apply(wireBatch([
                ["op": "props", "id": textID, "set": ["text": "Middle"]],
                ["op": "props", "id": btnID, "set": ["ariaPressed": "mixed"]],
            ]))
            host.prepareRoutes([root, detail], in: nav)
            valObs.invalidate()
            XCTAssertTrue(valReentered)
            XCTAssertEqual(item.accessibilityLabel, "Newest",
                           "accessibilityValue post-set observer must not be overwritten by stale outer accessibilityLabel")
            _ = session
            endCurrentSession()
        }
    }

    func testSearchFieldReplacementReentryDuringPriorDetachInstallsLiveReplacement() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "navigation bar requires a hosted window scene") }
        let stub = RouteHatchBackStub()
        let (session, host, nav, detail) = try pushNavBackDetail(in: scene, natives: stub)
        let root = try XCTUnwrap(nav.stackRoutes.first as? RouteController)
        let header = try XCTUnwrap(HeaderShape.bar(of: detail.node)?.header)
        let existingKids = (host.logicalChildren[header.id] ?? header.authoredChildNodes.map(\.id)).map(Int.init)
        let search1ID = 984_101, search2ID = 984_102
        session.presenter.apply(wireBatch([
            ["op": "create", "id": search1ID, "kind": "input", "props": ["type": "search", "placeholder": "First"]],
            ["op": "children", "id": Int(header.id), "ids": existingKids + [search1ID]],
        ]))
        host.prepareRoutes([root, detail], in: nav)
        let firstSC = try XCTUnwrap(detail.search?.controller)
        XCTAssertTrue(detail.navigationItem.searchController === firstSC)

        var priorHit = false
        let obs = detail.navigationItem.observe(\.searchController, options: [.prior]) { _, change in
            guard change.isPrior, !priorHit else { return }
            priorHit = true
            host.prepareRoutes([root, detail], in: nav)
        }
        session.presenter.apply(wireBatch([
            ["op": "create", "id": search2ID, "kind": "input", "props": ["type": "search", "placeholder": "Second"]],
            ["op": "children", "id": Int(header.id), "ids": existingKids + [search2ID]],
        ]))
        obs.invalidate()
        XCTAssertTrue(priorHit)
        let liveSearch = try XCTUnwrap(detail.search)
        XCTAssertEqual(liveSearch.field?.id, UInt32(search2ID))
        XCTAssertFalse(liveSearch.controller === firstSC)
        XCTAssertTrue(detail.navigationItem.searchController === liveSearch.controller,
                      "replacement searchController must be installed after .prior detach re-entry")
        _ = session
        endCurrentSession()
    }

    func testSearchFieldReplacementReentryDuringCloseInstallsLiveReplacement() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "navigation bar requires a hosted window scene") }
        let stub = RouteHatchBackStub()
        let (session, host, nav, detail) = try pushNavBackDetail(in: scene, natives: stub)
        let root = try XCTUnwrap(nav.stackRoutes.first as? RouteController)
        let header = try XCTUnwrap(HeaderShape.bar(of: detail.node)?.header)
        let existingKids = (host.logicalChildren[header.id] ?? header.authoredChildNodes.map(\.id)).map(Int.init)
        let search1ID = 984_201, search2ID = 984_202
        session.presenter.apply(wireBatch([
            ["op": "create", "id": search1ID, "kind": "input", "props": ["type": "search", "placeholder": "Active1"]],
            ["op": "children", "id": Int(header.id), "ids": existingKids + [search1ID]],
        ]))
        host.prepareRoutes([root, detail], in: nav)
        let firstSC = try XCTUnwrap(detail.search?.controller)
        XCTAssertTrue(detail.navigationItem.searchController === firstSC)
        firstSC.isActive = true
        until("first search controller became active") { firstSC.isActive }
        XCTAssertTrue(firstSC.isActive)

        var closeReentered = false
        let obs = firstSC.observe(\.isActive, options: [.new]) { _, _ in
            guard !closeReentered else { return }
            closeReentered = true
            host.prepareRoutes([root, detail], in: nav)
        }
        session.presenter.apply(wireBatch([
            ["op": "create", "id": search2ID, "kind": "input", "props": ["type": "search", "placeholder": "Active2"]],
            ["op": "children", "id": Int(header.id), "ids": existingKids + [search2ID]],
        ]))
        obs.invalidate()
        XCTAssertTrue(closeReentered, "isActive observer must have fired during search.close()")
        let liveSearch = try XCTUnwrap(detail.search)
        XCTAssertEqual(liveSearch.field?.id, UInt32(search2ID))
        XCTAssertFalse(liveSearch.controller === firstSC)
        XCTAssertTrue(detail.navigationItem.searchController === liveSearch.controller,
                      "replacement searchController must replace closed first controller without stranding search1")
        _ = session
        endCurrentSession()
    }

    func testSearchStylePlacementChangePriorObserverDoesNotRecurse() throws {
        guard #available(iOS 26.0, *) else { throw XCTSkip("preferredSearchBarPlacement requires iOS 26") }
        guard let scene = hostedWindowScene() else { throw missing("scene", "navigation bar requires a hosted window scene") }
        let stub = RouteHatchBackStub()
        let (session, host, nav, detail) = try pushNavBackDetail(in: scene, natives: stub)
        let root = try XCTUnwrap(nav.stackRoutes.first as? RouteController)
        let header = try XCTUnwrap(HeaderShape.bar(of: detail.node)?.header)
        let existingKids = (host.logicalChildren[header.id] ?? header.authoredChildNodes.map(\.id)).map(Int.init)
        let searchID = 984_301
        session.presenter.apply(wireBatch([
            ["op": "create", "id": searchID, "kind": "input", "props": ["type": "search", "placeholder": "Style"]],
            ["op": "children", "id": Int(header.id), "ids": existingKids + [searchID]],
        ]))
        host.prepareRoutes([root, detail], in: nav)
        XCTAssertEqual(detail.navigationItem.preferredSearchBarPlacement, .automatic)

        var placementWrites = 0
        let obs = detail.navigationItem.observe(\.preferredSearchBarPlacement, options: [.prior]) { _, change in
            guard change.isPrior, placementWrites < 12 else { return }
            placementWrites += 1
            host.prepareRoutes([root, detail], in: nav)
        }
        session.presenter.apply(wireBatch([
            ["op": "props", "id": searchID, "set": ["searchStyle": "minimized"]],
        ]))
        obs.invalidate()
        XCTAssertEqual(placementWrites, 1, "placement-only searchStyle change must not recursively re-enter setter before commit")
        XCTAssertEqual(detail.navigationItem.preferredSearchBarPlacement, .integratedButton)
        _ = session
        endCurrentSession()
    }

    func testDirectNavMutationDuringSearchFieldReentryDoesNotResurrectRemovedRoot() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "navigation bar requires a hosted window scene") }
        let stub = RouteHatchBackStub()
        let (session, host, nav, detail) = try pushNavBackDetail(in: scene, natives: stub)
        let root = try XCTUnwrap(nav.stackRoutes.first as? RouteController)
        let header = try XCTUnwrap(HeaderShape.bar(of: detail.node)?.header)
        let existingKids = (host.logicalChildren[header.id] ?? header.authoredChildNodes.map(\.id)).map(Int.init)
        let searchID = 984_401
        session.presenter.apply(wireBatch([
            ["op": "create", "id": searchID, "kind": "input", "props": ["type": "search", "placeholder": "Mutate"]],
            ["op": "children", "id": Int(header.id), "ids": existingKids + [searchID]],
        ]))
        detail.detachSearch()
        detail.projectedSource = nil
        var rootHatchedAfterRemoval = 0
        var removedInPrior = false
        stub.onRoute = { event, controller, _ in
            if removedInPrior, controller === root, event == .changed {
                rootHatchedAfterRemoval += 1
            }
        }
        let obs = detail.navigationItem.observe(\.searchController, options: [.prior]) { _, change in
            guard change.isPrior, !removedInPrior else { return }
            removedInPrior = true
            nav.setViewControllers([detail], animated: false)
            host.prepareRoutes([root, detail], in: nav)
        }
        host.prepareRoutes([root, detail], in: nav)
        obs.invalidate()
        stub.onRoute = nil
        XCTAssertTrue(removedInPrior)
        XCTAssertEqual(nav.viewControllers.count, 1)
        XCTAssertTrue(nav.topViewController === detail)
        XCTAssertNotNil(detail.navigationItem.searchController)
        XCTAssertEqual(rootHatchedAfterRemoval, 0, "deferred search flush must not resurrect removed root")
        XCTAssertFalse(detail.pushed, "sole remaining controller must not stay pushed=true after direct stack mutation")
        _ = session
        endCurrentSession()
    }

    func testWrappedBackActionCopyingAllPublicFieldsSurvivesSplitCollapseAndExpand() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "split navigation bar requires a hosted window scene") }
        let compactFrame = CGRect(x: 0, y: 0, width: 402, height: 874)
        let regularFrame = CGRect(x: 0, y: 0, width: 1100, height: 800)

        func resize(_ win: UIWindow, frame: CGRect, horizontal: UIUserInterfaceSizeClass) {
            win.traitOverrides.horizontalSizeClass = horizontal
            win.frame = frame
            win.rootViewController?.view.frame = win.bounds
            win.layoutIfNeeded()
        }

        let stub = RouteHatchBackStub()
        let session = try boot("SPLIT_BACK_GUARD", in: scene, frame: regularFrame, natives: stub)
        let testWindow = try XCTUnwrap(window)
        resize(testWindow, frame: regularFrame, horizontal: .regular)
        let host = session.presenter.navigationHost
        until("expanded split settled") {
            host.split != nil && host.split?.controller.isCollapsed == false && !host.transitioning
        }
        let columns = try XCTUnwrap(host.split)
        session.presenter.press(try XCTUnwrap(node("open-split-detail")).id)
        until("expanded split detail mounted") {
            columns.detailRoutes.count == 1 && !columns.nested && !columns.adapting && !host.transitioning
        }
        let detail = try XCTUnwrap(columns.detailRoutes.first)
        var wrapped = false
        var retainedOriginal: UIAction?
        var wrappedAction: UIAction?
        var obs: NSKeyValueObservation?
        obs = detail.navigationItem.observe(\.backAction, options: [.new]) { item, _ in
            guard !wrapped, let current = item.backAction else { return }
            wrapped = true
            retainedOriginal = current
            let wrapper = UIAction(title: current.title, identifier: current.identifier) { _ in }
            wrapper.accessibilityIdentifier = current.accessibilityIdentifier
            item.backAction = wrapper
            wrappedAction = item.backAction
        }

        resize(testWindow, frame: compactFrame, horizontal: .compact)
        until("collapsed split settled with full-copy wrapper") {
            columns.controller.isCollapsed && columns.nested && !columns.adapting && !host.splitRecordsPending && wrappedAction != nil
        }
        obs?.invalidate()
        obs = nil
        let original = try XCTUnwrap(retainedOriginal)
        let expected = try XCTUnwrap(wrappedAction)
        XCTAssertNil(original.accessibilityIdentifier,
                     "Exact must not stamp any temporary accessibilityIdentifier onto its installed backAction")
        XCTAssertTrue(detail.navigationItem.backAction === expected,
                      "wrapper forwarding title, identifier, and accessibilityIdentifier must remain installed after collapse")
        XCTAssertEqual(detail.projectedBackAction?.overriddenByHatch, true,
                       "Exact must distinguish its UIKit-copied backAction from a wrapper by copy identity")

        resize(testWindow, frame: regularFrame, horizontal: .regular)
        until("expanded split settled keeping wrapper") {
            !columns.controller.isCollapsed && !columns.nested && !columns.adapting && !host.splitRecordsPending
        }
        XCTAssertTrue(detail.navigationItem.backAction === expected,
                      "expanding split must not clear an observer's wrapper that copied all public fields")
        endCurrentSession()
    }

    func testHatchReplacingStackInSetRoutesAndPlacementObserverRemovingRouteDoNotResurrectOrDispatchStale() throws {
        guard #available(iOS 26.0, *) else { throw XCTSkip("preferredSearchBarPlacement requires iOS 26") }
        guard let scene = hostedWindowScene() else { throw missing("scene", "requires hosted window scene") }

        // 1. .changed hatch replacing [root, detail] with [detail] during setRoutes stays [detail].
        do {
            let stub = RouteHatchBackStub()
            let (session, host, nav, detail) = try pushNavBackDetail(in: scene, natives: stub)
            let root = try XCTUnwrap(nav.stackRoutes.first as? RouteController)
            detail.projected = nil
            var replaced = false
            stub.onRoute = { event, controller, _ in
                if !replaced, event == .changed, controller === detail {
                    replaced = true
                    nav.setViewControllers([detail], animated: false)
                }
            }
            host.setRoutes([root, detail], in: nav)
            stub.onRoute = nil
            XCTAssertTrue(replaced)
            XCTAssertEqual(nav.viewControllers.count, 1, "setRoutes must consume authoritative routes from prepareRoutes")
            XCTAssertTrue(nav.topViewController === detail)
            XCTAssertFalse(detail.pushed)
            _ = session
            endCurrentSession()
        }

        // 2. preferredSearchBarPlacement observer removing detail with pending dataset change suppresses stale .changed hatch.
        do {
            let stub = RouteHatchBackStub()
            let (session, host, nav, detail) = try pushNavBackDetail(in: scene, natives: stub)
            let root = try XCTUnwrap(nav.stackRoutes.first as? RouteController)
            let header = try XCTUnwrap(HeaderShape.bar(of: detail.node)?.header)
            let existingKids = (host.logicalChildren[header.id] ?? header.authoredChildNodes.map(\.id)).map(Int.init)
            let searchID = 985_101
            session.presenter.apply(wireBatch([
                ["op": "create", "id": searchID, "kind": "input", "props": ["type": "search", "placeholder": "Remove"]],
                ["op": "children", "id": Int(header.id), "ids": existingKids + [searchID]],
            ]))
            host.prepareRoutes([root, detail], in: nav)
            var removed = false
            var staleDetailHatch = 0
            stub.onRoute = { event, controller, _ in
                if removed, controller === detail, event == .changed { staleDetailHatch += 1 }
            }
            let obs = detail.navigationItem.observe(\.preferredSearchBarPlacement, options: [.new]) { _, _ in
                guard !removed else { return }
                removed = true
                nav.setViewControllers([root], animated: false)
            }
            session.presenter.apply(wireBatch([
                ["op": "props", "id": searchID, "set": ["searchStyle": "minimized"]],
                ["op": "props", "id": Int(detail.node.id), "set": ["data-trigger": "changed"]],
            ]))
            obs.invalidate()
            stub.onRoute = nil
            XCTAssertTrue(removed)
            XCTAssertEqual(staleDetailHatch, 0, "search write removing route must revalidate membership before routeHatch")
            _ = session
            endCurrentSession()
        }
    }

    func testPriorTitleMutationPostSetPlacementLoopAndHatchDefinesPresentationContext() throws {
        guard #available(iOS 26.0, *) else { throw XCTSkip("preferredSearchBarPlacement requires iOS 26") }
        guard let scene = hostedWindowScene() else { throw missing("scene", "requires hosted window scene") }

        // 1. .prior title observer changing heading Outer -> Nested keeps Nested displayed and cached.
        do {
            let stub = RouteHatchBackStub()
            let (session, host, nav, detail) = try pushNavBackDetail(in: scene, natives: stub)
            let root = try XCTUnwrap(nav.stackRoutes.first as? RouteController)
            let heading = try XCTUnwrap(HeaderShape.bar(of: detail.node)?.heading)
            var priorSwitched = false
            let obs = detail.navigationItem.observe(\.title, options: [.prior]) { _, change in
                guard change.isPrior, !priorSwitched else { return }
                priorSwitched = true
                session.presenter.apply(wireBatch([
                    ["op": "props", "id": Int(heading.id), "set": ["text": "Nested"], "clear": []],
                ]))
                host.prepareRoutes([root, detail], in: nav)
            }
            session.presenter.apply(wireBatch([
                ["op": "props", "id": Int(heading.id), "set": ["text": "Outer"], "clear": []],
            ]))
            host.prepareRoutes([root, detail], in: nav)
            obs.invalidate()
            XCTAssertTrue(priorSwitched)
            XCTAssertEqual(detail.navigationItem.title, "Nested", "outer uncommitted title setter must not overwrite Nested")
            XCTAssertEqual(detail.projectedSource?.title, "Nested")
            host.appearanceChanged()
            XCTAssertEqual(detail.navigationItem.title, "Nested")
            _ = session
            endCurrentSession()
        }

        // 2. Repeated post-set searchStyle placement flips stay iterative (no unbounded preparePasses depth)
        //    and unchanged search refreshes preserve hatch-written definesPresentationContext = false.
        do {
            let stub = RouteHatchBackStub()
            let (session, host, nav, detail) = try pushNavBackDetail(in: scene, natives: stub)
            let root = try XCTUnwrap(nav.stackRoutes.first as? RouteController)
            let header = try XCTUnwrap(HeaderShape.bar(of: detail.node)?.header)
            let existingKids = (host.logicalChildren[header.id] ?? header.authoredChildNodes.map(\.id)).map(Int.init)
            let searchID = 985_201
            session.presenter.apply(wireBatch([
                ["op": "create", "id": searchID, "kind": "input", "props": ["type": "search", "placeholder": "Loop"]],
                ["op": "children", "id": Int(header.id), "ids": existingKids + [searchID]],
            ]))
            host.prepareRoutes([root, detail], in: nav)
            XCTAssertTrue(detail.definesPresentationContext)
            detail.definesPresentationContext = false
            host.prepareRoutes([root, detail], in: nav)
            XCTAssertFalse(detail.definesPresentationContext, "unchanged search refresh must preserve hatch definesPresentationContext")

            var flips = 0
            var maxDepth = 0
            let obs = detail.navigationItem.observe(\.preferredSearchBarPlacement, options: [.new]) { _, _ in
                if let depth = host.preparePasses[ObjectIdentifier(nav)]?.depth {
                    maxDepth = max(maxDepth, depth)
                }
                guard flips < 12 else { return }
                flips += 1
                let nextStyle = flips % 2 == 1 ? "automatic" : "minimized"
                session.presenter.apply(wireBatch([
                    ["op": "props", "id": searchID, "set": ["searchStyle": nextStyle]],
                ]))
                host.prepareRoutes([root, detail], in: nav)
            }
            session.presenter.apply(wireBatch([
                ["op": "props", "id": searchID, "set": ["searchStyle": "minimized"]],
            ]))
            host.prepareRoutes([root, detail], in: nav)
            obs.invalidate()
            XCTAssertEqual(flips, 12, "all 12 placement flips must execute")
            XCTAssertEqual(detail.navigationItem.preferredSearchBarPlacement, .integratedButton)
            XCTAssertLessThanOrEqual(maxDepth, 2, "post-set search placement flips must join active sweep without recursing (maxDepth=\(maxDepth))")
            _ = session
            endCurrentSession()
        }
    }

    /// Re-entry during `scrollEdgeAppearance` stays bounded without recursing, direct nav removal
    /// during `hidesSearchBarWhenScrolling` aborts the stale route before its hatch, and replacing
    /// a search field preserves a hatch-cleared `definesPresentationContext`.
    func testScrollEdgeReentryRemovalRevalidationAndFirstSearchContext() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "requires hosted window scene") }

        // 1. scrollEdgeAppearance observer calling prepareRoutes does not recurse.
        do {
            let stub = RouteHatchBackStub()
            let (session, host, nav, detail) = try pushNavBackDetail(in: scene, natives: stub)
            let root = try XCTUnwrap(nav.stackRoutes.first as? RouteController)
            var reentries = 0
            var maxDepth = 0
            let obs = detail.navigationItem.observe(\.scrollEdgeAppearance, options: [.new]) { _, _ in
                if let depth = host.preparePasses[ObjectIdentifier(nav)]?.depth {
                    maxDepth = max(maxDepth, depth)
                }
                guard reentries < 12 else { return }
                reentries += 1
                host.prepareRoutes([root, detail], in: nav)
            }
            session.presenter.apply(wireBatch([
                ["op": "props", "id": Int(detail.node.id), "set": ["navigationBar": "transparent"]],
            ]))
            host.prepareRoutes([root, detail], in: nav)
            obs.invalidate()
            XCTAssertEqual(reentries, 1, "scrollEdgeAppearance observer must not recurse into repeated appearance writes")
            XCTAssertLessThanOrEqual(maxDepth, 2)
            XCTAssertNotNil(detail.navigationItem.scrollEdgeAppearance)
            _ = session
            endCurrentSession()
        }

        // 2. Direct nav removal during hidesSearchBarWhenScrolling aborts detail's hatch and returns [root].
        do {
            let stub = RouteHatchBackStub()
            let (session, host, nav, detail) = try pushNavBackDetail(in: scene, natives: stub)
            let root = try XCTUnwrap(nav.stackRoutes.first as? RouteController)
            let header = try XCTUnwrap(HeaderShape.bar(of: detail.node)?.header)
            let existingKids = (host.logicalChildren[header.id] ?? header.authoredChildNodes.map(\.id)).map(Int.init)
            let searchID = 985_301
            session.presenter.apply(wireBatch([
                ["op": "create", "id": searchID, "kind": "input", "props": ["type": "search", "placeholder": "Hide"]],
                ["op": "children", "id": Int(header.id), "ids": existingKids + [searchID]],
            ]))
            session.presenter.apply(wireBatch([
                ["op": "props", "id": searchID, "set": ["value": "query"]],
            ]))
            host.prepareRoutes([root, detail], in: nav)
            XCTAssertFalse(detail.navigationItem.hidesSearchBarWhenScrolling)
            detail.navigationItem.hidesSearchBarWhenScrolling = true
            var detailHatched = false
            stub.onRoute = { _, controller, _ in
                if controller === detail { detailHatched = true }
            }
            var removed = false
            let obs = detail.navigationItem.observe(\.hidesSearchBarWhenScrolling, options: [.new]) { _, _ in
                guard !removed else { return }
                removed = true
                nav.setViewControllers([root], animated: false)
            }
            let winning = host.prepareRoutes([root, detail], in: nav)
            obs.invalidate()
            XCTAssertTrue(removed)
            XCTAssertEqual(winning.map(ObjectIdentifier.init), [ObjectIdentifier(root)])
            XCTAssertFalse(detailHatched, "removed detail must not receive a route hatch callback")
            _ = session
            endCurrentSession()
        }

        // 3. Replacing a search field preserves hatch-cleared definesPresentationContext.
        do {
            let stub = RouteHatchBackStub()
            let (session, host, nav, detail) = try pushNavBackDetail(in: scene, natives: stub)
            let root = try XCTUnwrap(nav.stackRoutes.first as? RouteController)
            let header = try XCTUnwrap(HeaderShape.bar(of: detail.node)?.header)
            let existingKids = (host.logicalChildren[header.id] ?? header.authoredChildNodes.map(\.id)).map(Int.init)
            let firstID = 985_311
            let secondID = 985_312
            session.presenter.apply(wireBatch([
                ["op": "create", "id": firstID, "kind": "input", "props": ["type": "search", "placeholder": "First"]],
                ["op": "children", "id": Int(header.id), "ids": existingKids + [firstID]],
            ]))
            host.prepareRoutes([root, detail], in: nav)
            XCTAssertTrue(detail.definesPresentationContext)
            detail.definesPresentationContext = false
            session.presenter.apply(wireBatch([
                ["op": "create", "id": secondID, "kind": "input", "props": ["type": "search", "placeholder": "Second"]],
                ["op": "children", "id": Int(header.id), "ids": existingKids + [secondID]],
            ]))
            host.prepareRoutes([root, detail], in: nav)
            XCTAssertFalse(detail.definesPresentationContext, "replacing search field must preserve hatch definesPresentationContext = false")
            _ = session
            endCurrentSession()
        }
    }

    func testAbortedKeptImageRevertAbortedNewConfigureAndHeaderFamilyAppearanceReentry() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "requires hosted window scene") }

        // 1. Aborted kept-item image change A -> B still restores A on retry instead of leaving stale B.
        do {
            let stub = RouteHatchBackStub()
            let (session, host, nav, detail) = try pushNavBackDetail(in: scene, natives: stub)
            let btnID = 985_401
            let iconID = 985_402
            session.presenter.apply(wireBatch([
                ["op": "create", "id": btnID, "kind": "button", "props": [:]],
                ["op": "create", "id": iconID, "kind": "image", "props": ["symbolName": "heart"]],
                ["op": "children", "id": btnID, "ids": [iconID]],
            ]))
            let btn = try XCTUnwrap(session.presenter.views[UInt32(btnID)])
            let itemA = HeaderShape.Item(btn)
            let barA = host.barItem(itemA, detail)
            let imageA = try XCTUnwrap(barA.image)

            session.presenter.apply(wireBatch([
                ["op": "props", "id": iconID, "set": ["symbolName": "star"]],
            ]))
            let itemB = HeaderShape.Item(btn)
            var current = true
            let barAborted = host.barItem(itemB, detail) {
                let value = current
                current = false
                return value
            }
            XCTAssertTrue(barAborted === barA)
            XCTAssertTrue(detail.dirtyBarItems.contains(UInt32(btnID)), "aborted kept-item image update must remain dirty")
            XCTAssertNotEqual(barA.image?.pngData(), imageA.pngData(), "aborted pass wrote image B onto kept bar item")

            session.presenter.apply(wireBatch([
                ["op": "props", "id": iconID, "set": ["symbolName": "heart"]],
            ]))
            let retried = host.barItem(itemA, detail)
            XCTAssertTrue(retried === barA)
            XCTAssertFalse(detail.dirtyBarItems.contains(UInt32(btnID)), "completed retry must clear dirtyBarItems")
            XCTAssertEqual(barA.image?.pngData(), imageA.pngData(), "retry reverting to image A must overwrite stale image B")
            _ = (nav, session)
            endCurrentSession()
        }

        // 2. Aborted new-item configure marks the item dirty so the retry completes configure instead of hitting cache.
        do {
            let stub = RouteHatchBackStub()
            let (session, host, nav, detail) = try pushNavBackDetail(in: scene, natives: stub)
            let btnID = 985_411
            let labelID = 985_412
            session.presenter.apply(wireBatch([
                ["op": "create", "id": btnID, "kind": "button", "props": ["testId": "fresh-btn", "disabled": "true"]],
                ["op": "create", "id": labelID, "kind": "text", "props": ["text": "Fresh"]],
                ["op": "children", "id": btnID, "ids": [labelID]],
            ]))
            let btn = try XCTUnwrap(session.presenter.views[UInt32(btnID)])
            let shapeItem = HeaderShape.Item(btn)
            let aborted = host.barItem(shapeItem, detail) { false }
            XCTAssertTrue(detail.dirtyBarItems.contains(UInt32(btnID)), "aborted new-item configure must stay dirty")
            XCTAssertNil(aborted.accessibilityIdentifier)
            XCTAssertTrue(aborted.isEnabled)

            let completed = host.barItem(shapeItem, detail) { true }
            XCTAssertTrue(completed === aborted)
            XCTAssertFalse(detail.dirtyBarItems.contains(UInt32(btnID)))
            XCTAssertEqual(completed.accessibilityIdentifier, "fresh-btn", "retry must run configure to completion")
            XCTAssertFalse(completed.isEnabled)
            _ = (nav, session)
            endCurrentSession()
        }

        // 3. Re-entrant prepareRoutes fired during HeaderFamily typography refresh replays after applyingAppearance resets.
        do {
            let stub = RouteHatchBackStub()
            let (session, host, nav, detail) = try pushNavBackDetail(in: scene, natives: stub)
            let root = try XCTUnwrap(nav.stackRoutes.first as? RouteController)
            let header = try XCTUnwrap(HeaderShape.bar(of: detail.node)?.header)
            let heading = try XCTUnwrap(HeaderShape.bar(of: detail.node)?.heading)
            session.presenter.apply(wireBatch([
                ["op": "style", "id": Int(header.id), "style": ["font_family": 2, "written": ["font_family"]]],
            ]))
            host.prepareRoutes([root, detail], in: nav)
            XCTAssertTrue(detail.titleInk.hasHeaderFamily)
            detail.navigationItem.standardAppearance = UINavigationBarAppearance()
            var reentered = false
            let obs = detail.navigationItem.observe(\.standardAppearance, options: [.new]) { _, _ in
                guard !reentered else { return }
                reentered = true
                heading.props["text"] = "AfterFamilyRefresh"
                host.prepareRoutes([root, detail], in: nav)
            }
            (nav.navigationBar as? RouteNavigationBar)?.appearanceChanged?()
            obs.invalidate()
            XCTAssertTrue(reentered, "HeaderFamily refresh must trigger appearance observer")
            XCTAssertEqual(detail.navigationItem.title, "AfterFamilyRefresh",
                           "prepareRoutes deferred during out-of-band updateFamily must replay once applyingAppearance clears")
            _ = session
            endCurrentSession()
        }
    }
}
#endif
