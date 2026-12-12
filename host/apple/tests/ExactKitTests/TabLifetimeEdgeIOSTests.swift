#if os(iOS)
import UIKit
import XCTest
@testable import ExactKit
@testable import ExactNavigation
@testable import ExactNativeViews

/// Regression tests for pre-mount bar removal, collateral/visibility reconciliation priority,
/// warm-install displaced items, 6-tab More scratch-bar recovery, and search-tab ID collisions.
final class TabLifetimeEdgeIOSTests: XCTestCase {
    private var window: UIWindow?
    private var sessions: [ExactSession] = []
    private var wasAnimationsEnabled = true

    override func setUp() {
        super.setUp()
        wasAnimationsEnabled = UIView.areAnimationsEnabled
        UIView.setAnimationsEnabled(false)
    }

    override func tearDown() {
        for session in sessions { session.destroy() }
        sessions = []
        window?.isHidden = true
        window?.rootViewController = nil
        window?.windowScene = nil
        window = nil
        NativeViews.uninstallTable()
        UIView.setAnimationsEnabled(wasAnimationsEnabled)
        super.tearDown()
    }

    private func bootLaunch(_ key: String, label: String, natives: TabContainerStub,
                            connected: Bool = false,
                            size: CGSize = CGSize(width: 402, height: 874)) throws -> (ExactSession, UIWindow) {
        let env = ProcessInfo.processInfo.environment
        let plan = try Data(contentsOf: URL(fileURLWithPath: try XCTUnwrap(env[key], "build.mjs --test --ios compiles \(key)")))
        if connected { natives.connect() }
        let previousMake = NativeModuleLink.make
        NativeModuleLink.make = { natives }
        let session = ExactApp.shared.makeSession(label: label)
        NativeModuleLink.make = previousMake
        sessions.append(session)
        let view = ExactView(session: session)
        let host = UIViewController()
        let scene = hostedWindowScene()
        let frame = CGRect(origin: .zero, size: size)
        let window = scene.map { UIWindow(windowScene: $0) } ?? UIWindow(frame: frame)
        window.frame = frame
        window.rootViewController = host
        window.makeKeyAndVisible()
        host.view.addSubview(view)
        self.window?.isHidden = true
        self.window?.rootViewController = nil
        self.window?.windowScene = nil
        self.window = window
        XCTAssertNil(session.boot(plan: plan, size: frame.size).error)
        view.frame = host.view.bounds
        view.layoutIfNeeded()
        let navigation = session.presenter.navigationHost
        waitFor("\(key): Exact tab owner mounted") {
            navigation.tabOwner?.viewIfLoaded?.window != nil
        }
        return (session, window)
    }

    private func renderedLabels(in view: UIView) -> [String] {
        ((view as? UILabel)?.text.map { [$0] } ?? []) + view.subviews.flatMap(renderedLabels)
    }

    func testAcceptedPreloadedBarRemovedInDidMoveToParentKeepsItemCrashFree() throws {
        guard hostedWindowScene() != nil else {
            throw missing("scene", "pre-mount bar removal under MallocScribble requires a hosted window scene")
        }
        for warm in [false, true] {
            if !warm, #unavailable(iOS 18.0) { continue }
            let stub = TabContainerStub()
            weak var deadBar: UITabBar?
            var capturedItem: UITabBarItem?
            let makeOwner: ([UIViewController]) -> UIViewController? = { stacks in
                let item = stacks[0].tabBarItem!
                capturedItem = item
                let owner = PreloadedBarRemovingOwner()
                let bar = UITabBar(frame: CGRect(x: 0, y: 0, width: 390, height: 58))
                deadBar = bar
                owner.barToRemoveOnDidMove = bar
                owner.view.addSubview(bar)
                bar.items = [item]
                bar.layoutIfNeeded()
                return owner
            }
            if warm { stub.makeContainer = makeOwner }
            let session: ExactSession = try autoreleasepool {
                let (s, _) = try bootLaunch(
                    warm ? "EXACT_FIXTURE_PLAN" : "EXACT_SEARCH_TAB_FORMS_PLAN",
                    label: warm ? "warm-premount-bar-remove" : "cold-premount-bar-remove",
                    natives: stub,
                    connected: warm
                )
                return s
            }
            if !warm {
                stub.makeContainer = makeOwner
                autoreleasepool { stub.connect() }
            }
            XCTAssertTrue(session.presenter.navigationHost.tabOwner is PreloadedBarRemovingOwner)
            waitFor("pre-mount accepted bar released during didMove(toParent:) (warm=\(warm))") { deadBar == nil }
            let held = try XCTUnwrap(capturedItem)
            held.badgeValue = "93"
            held.title = "AfterDidMove"
            XCTAssertEqual(held.title, "AfterDidMove")
            XCTAssertEqual(held.badgeValue, "93")
            stub.makeContainer = nil
            session.destroy()
            sessions.removeAll { $0 === session }
        }
    }

    func testSearchTabIdentifierCollisionDisambiguatesOrdinaryPanelInMakeTabsAndRestoreBuiltTabs() throws {
        guard #available(iOS 18.0, *) else { return }
        let stub = TabContainerStub()
        let (session, _) = try bootLaunch("EXACT_SEARCH_TAB_FORMS_PLAN", label: "search-id-collision", natives: stub)
        let nav = session.presenter.navigationHost
        let root = try XCTUnwrap(nav.container)
        let tabsModel = try XCTUnwrap(NavigationTabs.of(root, session.presenter))
        let searchIndex = try XCTUnwrap(NavigationHost.searchTab(tabsModel))
        let ordinaryIndex = try XCTUnwrap(tabsModel.panels.indices.first { $0 != searchIndex })
        let searchID = UISearchTab(viewControllerProvider: nil).identifier
        tabsModel.panels[ordinaryIndex].props["id"] = searchID

        // 1. Direct makeTabs construction must reserve UISearchTab's identifier before ordinary panels
        // AND retaining only the UISearchTab must not keep sibling UIViewControllers alive.
        weak var weakSibling: UIViewController?
        var retainedSearchTab: UITab?
        autoreleasepool {
            let vcs = tabsModel.panels.map { _ in UIViewController() }
            weakSibling = vcs[ordinaryIndex]
            let built = nav.makeTabs(vcs, tabsModel)
            XCTAssertEqual(Set(built.map(\.identifier)).count, built.count,
                           "makeTabs must never emit duplicate UITab identifiers (\(built.map(\.identifier)))")
            XCTAssertTrue(built[searchIndex] is UISearchTab)
            XCTAssertEqual(built[searchIndex].identifier, searchID)
            XCTAssertNotEqual(built[ordinaryIndex].identifier, searchID)
            retainedSearchTab = built[searchIndex]
        }
        XCTAssertNil(weakSibling, "retaining only UISearchTab must not retain unrelated sibling controllers")
        withExtendedLifetime(retainedSearchTab) {}

        // 2. Rebuild tabs with the colliding panel ID before cold decline so restoreBuiltTabs actually
        // exercises disambiguation around UISearchTab's fixed identifier.
        nav.retireTabs()
        nav.resync()
        waitFor("rebuilt tabs after colliding panel ID") { nav.tabController?.viewIfLoaded?.window != nil }
        stub.makeContainer = { _ in nil }
        stub.connect()
        let tbc = try XCTUnwrap(nav.tabController)
        XCTAssertEqual(Set(tbc.tabs.map(\.identifier)).count, tbc.tabs.count,
                       "restoreBuiltTabs must keep all UITab identifiers unique (\(tbc.tabs.map(\.identifier)))")
        XCTAssertNotEqual(tbc.tabs[ordinaryIndex].identifier, searchID)
        XCTAssertTrue(tbc.tab(forIdentifier: searchID) === tbc.tabs[searchIndex],
                      "tab(forIdentifier:) for search ID must resolve to the UISearchTab")
        stub.makeContainer = nil
    }

    func testLazyAcceptedContainerCreatingBarInViewDidLoadAndRemovingInDidMoveKeepsItemCrashFree() throws {
        guard hostedWindowScene() != nil else {
            throw missing("scene", "lazy accepted container bar removal requires a hosted window scene")
        }
        for warm in [false, true] {
            if !warm, #unavailable(iOS 18.0) { continue }
            let stub = TabContainerStub()
            weak var deadBar: UITabBar?
            var capturedItem: UITabBarItem?
            let makeOwner: ([UIViewController]) -> UIViewController? = { stacks in
                let item = stacks[0].tabBarItem!
                capturedItem = item
                let owner = LazyViewDidLoadBarOwner(item: item) { bar in deadBar = bar }
                XCTAssertNil(owner.viewIfLoaded, "lazy accepted owner must not have loaded view at return")
                return owner
            }
            if warm { stub.makeContainer = makeOwner }
            let session: ExactSession = try autoreleasepool {
                let (s, _) = try bootLaunch(
                    warm ? "EXACT_FIXTURE_PLAN" : "EXACT_SEARCH_TAB_FORMS_PLAN",
                    label: warm ? "warm-lazy-vdl-bar" : "cold-lazy-vdl-bar",
                    natives: stub,
                    connected: warm
                )
                return s
            }
            if !warm {
                stub.makeContainer = makeOwner
                autoreleasepool { stub.connect() }
            }
            XCTAssertTrue(session.presenter.navigationHost.tabOwner is LazyViewDidLoadBarOwner)
            waitFor("lazy viewDidLoad bar released during didMove(toParent:) (warm=\(warm))") { deadBar == nil }
            let held = try XCTUnwrap(capturedItem)
            held.badgeValue = "91"
            held.title = "AfterLazyRemove"
            XCTAssertEqual(held.title, "AfterLazyRemove")
            XCTAssertEqual(held.badgeValue, "91")
            stub.makeContainer = nil
            session.destroy()
            sessions.removeAll { $0 === session }
        }
    }

    func testDeclineHiddenExternalBarWithDisplacedAndActiveSiblingPreservesExactBarUpdates() throws {
        guard let scene = hostedWindowScene() else {
            throw missing("scene", "hidden external bar collateral active item test requires a hosted window scene")
        }
        let externalWindow = UIWindow(windowScene: scene)
        externalWindow.frame = CGRect(x: 0, y: 0, width: 402, height: 874)
        let extRoot = UIViewController()
        externalWindow.rootViewController = extRoot
        externalWindow.makeKeyAndVisible()
        defer {
            externalWindow.isHidden = true
            externalWindow.rootViewController = nil
            externalWindow.windowScene = nil
        }

        for warm in [false, true] {
            let hiddenBar = UITabBar(frame: CGRect(x: 0, y: 80, width: 390, height: 58))
            hiddenBar.isHidden = true
            extRoot.view.addSubview(hiddenBar)
            let stub = TabContainerStub()
            var activeSibling: UITabBarItem?
            let decline: ([UIViewController]) -> UIViewController? = { stacks in
                let displaced = stacks[0].tabBarItem!
                let sibling = stacks[1].tabBarItem!
                activeSibling = sibling
                stacks[0].tabBarItem = UITabBarItem(title: "Fresh0", image: nil, tag: 61)
                hiddenBar.items = [displaced, sibling]
                hiddenBar.layoutIfNeeded()
                return nil
            }
            if warm { stub.makeContainer = decline }
            let (session, _) = try bootLaunch(
                "EXACT_FIXTURE_PLAN",
                label: warm ? "warm-hidden-collateral" : "cold-hidden-collateral",
                natives: stub,
                connected: warm
            )
            if !warm {
                stub.makeContainer = decline
                stub.connect()
            }
            let tabs = try XCTUnwrap(session.presenter.navigationHost.tabController)
            let sibling = try XCTUnwrap(activeSibling)
            sibling.badgeValue = "94"
            tabs.tabBar.setNeedsLayout()
            tabs.tabBar.layoutIfNeeded()
            let labels = renderedLabels(in: tabs.tabBar)
            XCTAssertTrue(labels.contains("94"),
                          "Exact tabBar must keep live badge updates for active sibling after hidden bar reset (warm=\(warm), labels=\(labels))")
            hiddenBar.removeFromSuperview()
            stub.makeContainer = nil
            session.destroy()
            sessions.removeAll { $0 === session }
        }
    }

    func testSixTabLegacyForcedRemountDeclinePreservesMoreTabBarItemIdentityAndBadge() throws {
        guard hostedWindowScene() != nil else {
            throw missing("scene", "6-tab forced remount More recovery requires a hosted window scene")
        }
        let stub = TabContainerStub()
        let (session, _) = try bootLaunch("EXACT_MORE_TABS_PLAN", label: "more-forced-remount", natives: stub)
        let nav = session.presenter.navigationHost
        let tabs = try XCTUnwrap(nav.tabController)
        let moreItem = try XCTUnwrap(tabs.moreNavigationController.tabBarItem)
        moreItem.badgeValue = "9"
        stub.makeContainer = { stacks in
            autoreleasepool {
                let scratch = UITabBar(frame: CGRect(x: 0, y: 0, width: 390, height: 58))
                scratch.items = [moreItem]
                scratch.layoutIfNeeded()
            }
            // Force the remount branch in restoreAfterDeclinedTabContainer.
            stacks[0].view.removeFromSuperview()
            return nil
        }
        stub.connect()
        XCTAssertTrue(tabs.moreNavigationController.tabBarItem === moreItem,
                      "forced remount must preserve moreNavigationController.tabBarItem identity")
        XCTAssertEqual(tabs.moreNavigationController.tabBarItem?.badgeValue, "9")
        moreItem.badgeValue = "44"
        tabs.tabBar.setNeedsLayout()
        tabs.tabBar.layoutIfNeeded()
        let labels = renderedLabels(in: tabs.tabBar)
        XCTAssertTrue(labels.contains("44"),
                      "More item must continue rendering live badge updates after forced remount (\(labels))")
        stub.makeContainer = nil
    }

    func testSixTabLegacyTemporaryAdoptingDeclinePreservesMoreTabBarItemIdentityAndBadge() throws {
        guard hostedWindowScene() != nil else {
            throw missing("scene", "6-tab temporary-adopt decline requires a hosted window scene")
        }
        let stub = TabContainerStub()
        let (session, _) = try bootLaunch("EXACT_MORE_TABS_PLAN", label: "more-temp-adopt", natives: stub)
        let nav = session.presenter.navigationHost
        let tabs = try XCTUnwrap(nav.tabController)
        let moreItem = try XCTUnwrap(tabs.moreNavigationController.tabBarItem)
        moreItem.badgeValue = "12"
        stub.makeContainer = { stacks in
            autoreleasepool {
                let temp = UITabBarController()
                temp.setViewControllers(stacks, animated: false)
                temp.tabBar.layoutIfNeeded()
            }
            return nil
        }
        stub.connect()
        XCTAssertEqual(tabs.viewControllers?.count, 6)
        XCTAssertTrue(tabs.moreNavigationController.tabBarItem === moreItem,
                      "temporary-adopt 6-tab decline must preserve original moreNavigationController.tabBarItem")
        XCTAssertEqual(tabs.moreNavigationController.tabBarItem?.badgeValue, "12")
        moreItem.badgeValue = "55"
        tabs.tabBar.setNeedsLayout()
        tabs.tabBar.layoutIfNeeded()
        let labels = renderedLabels(in: tabs.tabBar)
        XCTAssertTrue(labels.contains("55"),
                      "preserved More item must continue rendering live badge updates (\(labels))")
        stub.makeContainer = nil
    }

    func testSixTabLegacyAcceptedColdLaunchPreservesDestinationMoreItemIdentityAndBadge() throws {
        guard hostedWindowScene() != nil else {
            throw missing("scene", "6-tab accepted cold launch More test requires a hosted window scene")
        }
        let stub = TabContainerStub()
        let (session, _) = try bootLaunch("EXACT_MORE_TABS_PLAN", label: "more-accepted-cold", natives: stub)
        var destController: UITabBarController?
        var destMoreItem: UITabBarItem?
        stub.makeContainer = { stacks in
            let dest = UITabBarController()
            dest.setViewControllers(stacks, animated: false)
            let more = dest.moreNavigationController.tabBarItem!
            more.badgeValue = "7"
            destController = dest
            destMoreItem = more
            return dest
        }
        stub.connect()
        let dest = try XCTUnwrap(destController)
        let more = try XCTUnwrap(destMoreItem)
        XCTAssertTrue(session.presenter.navigationHost.tabOwner === dest)
        XCTAssertTrue(dest.moreNavigationController.tabBarItem === more,
                      "rebindAdoptedTabBarControllers must preserve destination moreNavigationController.tabBarItem identity")
        XCTAssertEqual(dest.moreNavigationController.tabBarItem?.badgeValue, "7")
        more.badgeValue = "88"
        dest.tabBar.setNeedsLayout()
        dest.tabBar.layoutIfNeeded()
        let labels = renderedLabels(in: dest.tabBar)
        XCTAssertTrue(labels.contains("88"),
                      "destination More item must continue rendering live badge updates after handoff (\(labels))")
        stub.makeContainer = nil
    }

    func testAcceptedContainerRetiringTabsInViewDidLoadBeforeBuildingBarKeepsItemCrashFree() throws {
        guard hostedWindowScene() != nil else {
            throw missing("scene", "accepted container retire-before-bar test requires a hosted window scene")
        }
        for warm in [false, true] {
            if !warm, #unavailable(iOS 18.0) { continue }
            let stub = TabContainerStub()
            weak var hostSession: ExactSession?
            weak var deadBar: UITabBar?
            var capturedItem: UITabBarItem?
            let makeOwner: ([UIViewController]) -> UIViewController? = { stacks in
                let item = stacks[0].tabBarItem!
                capturedItem = item
                return RetireThenBuildBarOwner(
                    item: item,
                    onRetire: { hostSession?.presenter.navigationHost.retireTabs() },
                    onBarCreated: { bar in deadBar = bar }
                )
            }
            if warm { stub.makeContainer = makeOwner }
            let session: ExactSession = try autoreleasepool {
                let (s, _) = try bootLaunch(
                    warm ? "EXACT_FIXTURE_PLAN" : "EXACT_SEARCH_TAB_FORMS_PLAN",
                    label: warm ? "warm-retire-then-bar" : "cold-retire-then-bar",
                    natives: stub,
                    connected: false
                )
                return s
            }
            hostSession = session
            if warm {
                session.presenter.navigationHost.retireTabs()
                autoreleasepool {
                    stub.connect()
                    session.presenter.navigationHost.resync()
                }
            } else {
                stub.makeContainer = makeOwner
                autoreleasepool { stub.connect() }
            }
            waitFor("retire-then-build bar deallocated (warm=\(warm))") { deadBar == nil }
            let held = try XCTUnwrap(capturedItem)
            held.badgeValue = "77"
            held.title = "AfterRetireMount"
            XCTAssertEqual(held.title, "AfterRetireMount")
            XCTAssertEqual(held.badgeValue, "77")
            stub.makeContainer = nil
            session.destroy()
            sessions.removeAll { $0 === session }
        }
    }

    @available(iOS 18.0, *)
    func testRebindAdoptedTabBarControllerPreservesExplicitIndexZeroSelectionAndLiveUpdates() throws {
        guard hostedWindowScene() != nil else {
            throw missing("scene", "legacy rebind selection test requires a hosted window scene")
        }
        // 1. Subclass that explicitly sets selectedIndex = 0 inside setViewControllers preserves index 0 even when savedSelected was index 1.
        do {
            let stub = TabContainerStub()
            let (session, _) = try bootLaunch("EXACT_FIXTURE_PLAN", label: "rebind-explicit-zero", natives: stub)
            let nav = session.presenter.navigationHost
            let dest = CountingSetViewControllersTabBarController()
            var offered: [UIViewController] = []
            stub.makeContainer = { stacks in
                offered = stacks
                dest.setViewControllers(stacks, animated: false)
                dest.selectedIndex = 1
                dest.forceSelectZeroInSetViewControllers = true
                return dest
            }
            stub.connect()
            XCTAssertTrue(nav.tabOwner === dest, "tabOwner must point to the destination controller")
            XCTAssertEqual(dest.selectedIndex, 0,
                           "explicit selectedIndex=0 set inside restored setViewControllers must not be overwritten with prior selectedIndex=1")
            XCTAssertTrue(dest.selectedViewController === offered[0])
            offered[0].tabBarItem.title = "FreshLive-0"
            offered[0].tabBarItem.badgeValue = "88"
            dest.tabBar.setNeedsLayout()
            dest.tabBar.layoutIfNeeded()
            let labels = renderedLabels(in: dest.tabBar)
            XCTAssertTrue(labels.contains("FreshLive-0") && labels.contains("88"),
                          "adopted legacy stacks must render live tabBarItem updates (\(labels))")
            stub.makeContainer = nil
            session.destroy()
            sessions.removeAll { $0 === session }
        }
        // 2. Plain UITabBarController preserves non-zero selectedIndex = 1 and live updates.
        do {
            let stub = TabContainerStub()
            let (session, _) = try bootLaunch("EXACT_FIXTURE_PLAN", label: "rebind-preserve-one", natives: stub)
            let nav = session.presenter.navigationHost
            let dest = UITabBarController()
            var offered: [UIViewController] = []
            stub.makeContainer = { stacks in
                offered = stacks
                dest.setViewControllers(stacks, animated: false)
                dest.selectedIndex = 1
                return dest
            }
            stub.connect()
            XCTAssertTrue(nav.tabOwner === dest)
            XCTAssertEqual(dest.selectedIndex, 1, "plain destination selectedIndex=1 must survive rebind")
            XCTAssertTrue(dest.selectedViewController === offered[1])
            offered[0].tabBarItem.title = "FreshLive-1"
            offered[0].tabBarItem.badgeValue = "77"
            dest.tabBar.setNeedsLayout()
            dest.tabBar.layoutIfNeeded()
            let labels = renderedLabels(in: dest.tabBar)
            XCTAssertTrue(labels.contains("FreshLive-1") && labels.contains("77"),
                          "plain adopted legacy stacks must render live tabBarItem updates (\(labels))")
            stub.makeContainer = nil
            session.destroy()
            sessions.removeAll { $0 === session }
        }
    }

    @available(iOS 18.0, *)
    func testAcceptedHandoffGuardsOfferCreatedExternalBarAndSurvivesScratchBarAcrossAllPaths() throws {
        guard hostedWindowScene() != nil else {
            throw missing("scene", "accepted handoff scratch bar tests require a hosted window scene")
        }

        // 1. All 4 accept paths survive a scratch UITabBar deallocating during tabContainer.
        enum AcceptPath: CaseIterable { case warm, coldUITab, coldLegacyRetainedDisplaced, drawn }
        for path in AcceptPath.allCases {
            if path == .coldUITab, #unavailable(iOS 18.0) { continue }
            let stub = TabContainerStub()
            let key: String
            switch path {
            case .warm, .coldLegacyRetainedDisplaced: key = "EXACT_FIXTURE_PLAN"
            case .coldUITab: key = "EXACT_SEARCH_TAB_FORMS_PLAN"
            case .drawn: key = "EXACT_MORE_TABS_PLAN"
            }
            let (session, _) = try bootLaunch(key, label: "accept-scratch-\(path)", natives: stub, connected: path == .warm)
            let nav = session.presenter.navigationHost
            var retainedExactTBC: UITabBarController?
            if path == .drawn {
                if let tablist = nav.adoptedTablist.flatMap({ session.presenter.views[$0] }) {
                    session.presenter.apply(wireBatch([
                        ["op": "style", "id": Int(tablist.id),
                         "style": ["appearance": "none", "written": ["appearance"]]]
                    ]))
                }
                nav.retireTabs()
                nav.resync()
                waitFor("drawn container mounted") { nav.tabOwner is DrawnTabContainer }
            } else if path == .warm {
                nav.retireTabs()
            } else if path == .coldLegacyRetainedDisplaced {
                stub.onTabs = { vc, event in
                    if event == 0 { retainedExactTBC = vc as? UITabBarController }
                }
            }
            var testedItems: [UITabBarItem] = []
            stub.makeContainer = { stacks in
                let original = stacks[0].tabBarItem!
                testedItems.append(original)
                if path == .coldLegacyRetainedDisplaced {
                    let fresh = UITabBarItem(title: "Fresh", image: nil, tag: 41)
                    stacks[0].tabBarItem = fresh
                    testedItems.append(fresh)
                }
                autoreleasepool {
                    let scratch = UITabBar(frame: CGRect(x: 0, y: 0, width: 390, height: 58))
                    scratch.items = [original]
                    scratch.layoutIfNeeded()
                }
                return UIViewController()
            }
            if path == .warm { nav.resync() } else { stub.connect() }
            XCTAssertTrue(nav.hasAppTabContainer, "accept path \(path) must hand off")
            for item in testedItems {
                item.badgeValue = "7"
                item.title = "Safe-\(path)"
            }
            _ = retainedExactTBC
            stub.makeContainer = nil
            session.destroy()
            sessions.removeAll { $0 === session }
        }

        // 2. Owned standalone UITabBar inside accepted container refreshes on Exact tab updates and guards on dealloc.
        do {
            let stub = TabContainerStub()
            let (session, window) = try bootLaunch("EXACT_FIXTURE_PLAN", label: "owned-standalone-sync", natives: stub)
            let nav = session.presenter.navigationHost
            var ownerRef: StandaloneDidMoveBarOwner?
            stub.makeContainer = { stacks in
                let owner = StandaloneDidMoveBarOwner(item: stacks[0].tabBarItem!)
                ownerRef = owner
                return owner
            }
            stub.connect()
            window.layoutIfNeeded()
            let owner = try XCTUnwrap(ownerRef)
            XCTAssertTrue(owner.bar.selectedItem === owner.item, "owned standalone bar must preserve selectedItem")
            let root = try XCTUnwrap(nav.container)
            let tab0 = try XCTUnwrap(NavigationTabs.of(root, session.presenter)?.tabs.first)
            let tab0Text = try XCTUnwrap(tab0.childNodes.first(where: { $0.kind == "text" }))
            session.presenter.apply(wireBatch([
                ["op": "props", "id": Int(tab0Text.id), "set": ["text": "SyncedOwned"]],
            ]))
            nav.resyncTabItems()
            owner.bar.layoutIfNeeded()
            let labels = renderedLabels(in: owner.bar)
            XCTAssertTrue(labels.contains("SyncedOwned"), "Exact syncItems must refresh owned standalone bar without KVO (\(labels))")
            XCTAssertTrue(owner.bar.selectedItem === owner.item)
            stub.makeContainer = nil
            session.destroy()
            sessions.removeAll { $0 === session }
        }
    }

    func testForeignClearPlaceholderSiblingReclaimSelectionPreservationAndExplicitLegacyResign() throws {
        guard let scene = hostedWindowScene() else {
            throw missing("scene", "handoff edge tests require a hosted window scene")
        }
        let externalWindow = UIWindow(windowScene: scene)
        externalWindow.frame = CGRect(x: 0, y: 0, width: 402, height: 874)
        let extRoot = UIViewController()
        externalWindow.rootViewController = extRoot
        externalWindow.makeKeyAndVisible()
        defer {
            externalWindow.isHidden = true
            externalWindow.rootViewController = nil
            externalWindow.windowScene = nil
        }

        // 1. Foreign UITabBarController replacing placeholder with Account tab inside setTabs keeps Account.
        if #available(iOS 18.0, *) {
            let stub = TabContainerStub()
            let (session, _) = try bootLaunch("EXACT_SEARCH_TAB_FORMS_PLAN", label: "foreign-account-tab", natives: stub)
            let foreign = AccountReplacingTabBarController()
            let accountTab = UITab(title: "Account", image: nil, identifier: "app.account") { _ in UIViewController() }
            foreign.replacementTab = accountTab
            stub.makeContainer = { stacks in
                let stolen = UITab(title: "Stolen", image: nil, identifier: "app.stolen") { _ in stacks[0] }
                foreign.setTabs([stolen], animated: false)
                return nil
            }
            stub.connect()
            XCTAssertEqual(foreign.tabs.count, 1, "clearTabsWithPlaceholder must not wipe unrelated Account tab")
            XCTAssertTrue(foreign.tabs.first === accountTab)
            stub.makeContainer = nil
            session.destroy()
            sessions.removeAll { $0 === session }
        }

        // 2. Sibling tabBarItem replaced inside KVO observer during reclaimTabBarItems is preserved.
        do {
            let stub = TabContainerStub()
            let (session, _) = try bootLaunch("EXACT_FIXTURE_PLAN", label: "reclaim-sibling-kvo", natives: stub)
            let tabs = try XCTUnwrap(session.presenter.navigationHost.tabController)
            let vc0 = try XCTUnwrap(tabs.viewControllers?[0])
            let vc1 = try XCTUnwrap(tabs.viewControllers?[1])
            let siblingFresh = UITabBarItem(title: "SiblingFresh", image: nil, tag: 55)
            var swappedSibling = false
            let kvo = vc0.observe(\.tabBarItem, options: []) { _, _ in
                guard !swappedSibling else { return }
                swappedSibling = true
                vc1.tabBarItem = siblingFresh
            }
            stub.makeContainer = { _ in nil }
            stub.connect()
            kvo.invalidate()
            XCTAssertTrue(swappedSibling)
            XCTAssertTrue(vc1.tabBarItem === siblingFresh,
                          "reclaimTabBarItems must not overwrite a sibling tabBarItem replaced during KVO")
            stub.makeContainer = nil
            session.destroy()
            sessions.removeAll { $0 === session }
        }

        // 3. Standalone UITabBar selecting item 2 inside restored setItems preserves item 2.
        do {
            let bar = SelectionRestoringTabBar(frame: CGRect(x: 0, y: 80, width: 390, height: 58))
            extRoot.view.addSubview(bar)
            defer { bar.removeFromSuperview() }
            let item1 = UITabBarItem(title: "One", image: nil, tag: 1)
            let item2 = UITabBarItem(title: "Two", image: nil, tag: 2)
            bar.items = [item1, item2]
            bar.selectedItem = item1
            bar.layoutIfNeeded()
            bar.selectOnRestore = item2
            NavigationHost.refreshOwnedStandaloneTabBars(in: extRoot, items: [item1])
            XCTAssertTrue(bar.selectedItem === item2, "refreshOwnedStandaloneTabBars must preserve selection set synchronously inside setItems")
        }

        // 4. Destination UITabBarController selecting controller 0 inside restored setViewControllers preserves index 0.
        do {
            let stub = TabContainerStub()
            let (session, _) = try bootLaunch("EXACT_FIXTURE_PLAN", label: "rebind-select-index-zero", natives: stub)
            let dest = CountingSetViewControllersTabBarController()
            var offered: [UIViewController] = []
            stub.makeContainer = { stacks in
                offered = stacks
                dest.setViewControllers(stacks, animated: false)
                dest.selectedIndex = 1
                dest.forceSelectZeroInSetViewControllers = true
                return dest
            }
            stub.connect()
            XCTAssertEqual(dest.viewControllers?.count, offered.count)
            XCTAssertTrue(dest.selectedViewController === offered[0],
                          "rebindAdoptedTabBarControllers must preserve explicit selectedIndex = 0")
            stub.makeContainer = nil
            session.destroy()
            sessions.removeAll { $0 === session }
        }

        // 5. Declining legacy callback explicitly resigning UITextField then removing stack view keeps field dismissed.
        do {
            let stub = TabContainerStub()
            let (session, window) = try bootLaunch("EXACT_FIXTURE_PLAN", label: "legacy-explicit-resign", natives: stub)
            let tabs = try XCTUnwrap(session.presenter.navigationHost.tabController)
            let selected = try XCTUnwrap(tabs.selectedViewController)
            let field = UITextField(frame: CGRect(x: 16, y: 120, width: 200, height: 36))
            selected.view.addSubview(field)
            window.layoutIfNeeded()
            XCTAssertTrue(field.becomeFirstResponder())
            XCTAssertTrue(field.isFirstResponder)
            stub.makeContainer = { stacks in
                XCTAssertTrue(field.resignFirstResponder())
                stacks[0].view.removeFromSuperview()
                return nil
            }
            stub.connect()
            window.layoutIfNeeded()
            XCTAssertFalse(field.isFirstResponder, "explicit resignFirstResponder in declining legacy callback must stay dismissed")
            field.removeFromSuperview()
            stub.makeContainer = nil
            session.destroy()
            sessions.removeAll { $0 === session }
        }
    }

    @available(iOS 18.0, *)
    func testRealNativeFixtureRetainedUITabHandoff() throws {
        guard let scene = hostedWindowScene() else {
            throw missing("scene", "real fixture retained-UITab handoff requires a hosted window scene")
        }
        let env = ProcessInfo.processInfo.environment
        let plan = try Data(contentsOf: URL(fileURLWithPath: try XCTUnwrap(env["EXACT_SEARCH_TAB_FORMS_PLAN"])))
        let modulePath = try XCTUnwrap(env["EXACT_FIXTURE_MODULE"])
        setenv("EXACT_FIXTURE_CONTAINER", "retained-ui-tab", 1)
        defer { unsetenv("EXACT_FIXTURE_CONTAINER") }

        let session = ExactApp.shared.makeSession(label: "fixture-retained-ui-tab")
        sessions.append(session)
        let view = ExactView(session: session)
        let host = UIViewController()
        let window = UIWindow(windowScene: scene)
        window.frame = CGRect(x: 0, y: 0, width: 402, height: 874)
        window.rootViewController = host
        window.makeKeyAndVisible()
        host.view.addSubview(view)
        self.window?.isHidden = true
        self.window?.rootViewController = nil
        self.window?.windowScene = nil
        self.window = window
        XCTAssertNil(session.boot(plan: plan, size: window.bounds.size).error)
        view.frame = host.view.bounds
        view.layoutIfNeeded()
        let nav = session.presenter.navigationHost
        waitFor("initial UITab container mounted") { nav.tabController != nil && !nav.builtTabs.isEmpty }
        let initialStack0 = try XCTUnwrap(nav.tabPanels.first.flatMap { nav.tabStacks[$0] })
        session.nativeViews!.installArtifact(modulePath)
        waitFor("FixtureUITabBar adopted offered controllers") {
            nav.tabController == nil && nav.hasAppTabContainer && nav.tabOwner?.viewIfLoaded?.window != nil
        }
        let ownedTBC = try XCTUnwrap(nav.tabOwner as? UITabBarController)
        XCTAssertGreaterThanOrEqual(ownedTBC.tabs.count, 2)
        XCTAssertFalse(ownedTBC.tabs[0].viewController === initialStack0,
                       "retained initial UITab must cause Exact to supply a fresh controller in contents.tabs")
        ownedTBC.tabs[0].title = "FixtureLive"
        ownedTBC.tabs[0].badgeValue = "4"
        ownedTBC.tabBar.setNeedsLayout()
        ownedTBC.tabBar.layoutIfNeeded()
        let labels = renderedLabels(in: ownedTBC.tabBar)
        XCTAssertTrue(labels.contains("FixtureLive") && labels.contains("4"),
                      "FixtureUITabBar must render live UITab title and badge updates (\(labels))")
    }

    @available(iOS 18.0, *)
    func testRealNativeModulesDeclareTabContainerCapabilityInRoster() throws {
        guard let scene = hostedWindowScene() else {
            throw missing("scene", "real module ABI test requires a hosted window scene")
        }
        let env = ProcessInfo.processInfo.environment
        let defaultPath = try XCTUnwrap(env["EXACT_PACKAGE_REGISTRATION_MODULE"],
                                        "xctest.mjs builds EXACT_PACKAGE_REGISTRATION_MODULE")
        let overridePath = try XCTUnwrap(env["EXACT_FIXTURE_MODULE"],
                                         "build.mjs builds EXACT_FIXTURE_MODULE")
        func readABI(_ path: String) throws -> (tabs: UnsafeRawPointer?, tabContainer: UnsafeRawPointer?, declaresTabContainer: Bool?) {
            guard let lib = dlopen(path, RTLD_NOW | RTLD_LOCAL) else {
                XCTFail(String(cString: dlerror()))
                throw missing("dylib", path)
            }
            let sym = try XCTUnwrap(dlsym(lib, "exact_native_abi"))
            let abi = unsafeBitCast(sym, to: (@convention(c) () -> UnsafeRawPointer).self)()
            let rosterPtr = abi.load(fromByteOffset: 8, as: UnsafeRawPointer?.self)
            let rosterText = try XCTUnwrap(rosterPtr).assumingMemoryBound(to: CChar.self)
            let json = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(String(cString: rosterText).utf8)) as? [String: Any])
            let hatches = json["hatches"] as? [String: Any]
            return (
                abi.load(fromByteOffset: 144, as: UnsafeRawPointer?.self),
                abi.load(fromByteOffset: 152, as: UnsafeRawPointer?.self),
                hatches?["tabContainer"] as? Bool
            )
        }
        let defaultABI = try readABI(defaultPath)
        XCTAssertNotNil(defaultABI.tabs, "default ExactModule must export tabs slot (144)")
        XCTAssertNotNil(defaultABI.tabContainer, "default ExactModule keeps slot (152) populated for ABI 4 compatibility")
        XCTAssertEqual(defaultABI.declaresTabContainer, false, "default ExactModule must advertise hatches.tabContainer = false")
        let overrideABI = try readABI(overridePath)
        XCTAssertNotNil(overrideABI.tabs, "overriding ExactModule must export tabs slot (144)")
        XCTAssertNotNil(overrideABI.tabContainer, "overriding ExactModule must export tabContainer slot (152)")
        XCTAssertEqual(overrideABI.declaresTabContainer, true, "overriding ExactModule must advertise hatches.tabContainer = true")

        // End-to-end: loading the default module on a UITab-backed cold launch must cause zero window leaves.
        let plan = try Data(contentsOf: URL(fileURLWithPath: try XCTUnwrap(env["EXACT_SEARCH_TAB_FORMS_PLAN"])))
        let session = ExactApp.shared.makeSession(label: "abi-default-module")
        sessions.append(session)
        let view = ExactView(session: session)
        let host = UIViewController()
        let win = UIWindow(windowScene: scene)
        win.frame = CGRect(x: 0, y: 0, width: 402, height: 874)
        win.rootViewController = host
        win.makeKeyAndVisible()
        host.view.addSubview(view)
        self.window?.isHidden = true
        self.window?.rootViewController = nil
        self.window?.windowScene = nil
        self.window = win
        XCTAssertNil(session.boot(plan: plan, size: win.bounds.size).error)
        view.frame = host.view.bounds
        view.layoutIfNeeded()
        let nav = session.presenter.navigationHost
        waitFor("initial UITab container mounted") { nav.tabController != nil && !nav.builtTabs.isEmpty }
        let tabs = try XCTUnwrap(nav.tabController)
        let originalTabs = tabs.tabs
        let selected = try XCTUnwrap(tabs.selectedViewController)
        let probe = EdgeWindowLeaveProbe()
        var leaves = 0
        probe.onLeave = { leaves += 1 }
        selected.view.addSubview(probe)
        session.nativeViews!.installArtifact(defaultPath)
        waitFor("default module connected") { session.nativeViews!.hatchesConnected }
        waitForMainQueue()
        RunLoop.main.run(until: Date().addingTimeInterval(0.05))
        XCTAssertFalse(session.nativeViews!.hasTabContainerHatch)
        XCTAssertEqual(leaves, 0, "default ExactModule must not detach/restore UITabs on cold launch")
        XCTAssertEqual(tabs.tabs.count, originalTabs.count)
        for (before, after) in zip(originalTabs, tabs.tabs) {
            XCTAssertTrue(before === after, "UITab object identity must be preserved for default ExactModule")
        }
    }

    func testStandaloneTabBarDiscoveredBesideDeepSubtreeAndChildTabBarControllers() throws {
        guard hostedWindowScene() != nil else {
            throw missing("scene", "standalone bar discovery tests require a hosted window scene")
        }

        // 1. Standalone UITabBar on owner.view beside a 260-view subtree and 80 child VCs stays live and crash-free.
        do {
            let stub = TabContainerStub()
            let (session, window) = try bootLaunch("EXACT_FIXTURE_PLAN", label: "bfs-deep-route-bar", natives: stub)
            let nav = session.presenter.navigationHost
            weak var deadBar: UITabBar?
            var capturedItem: UITabBarItem?
            var strongBar: UITabBar?
            var ownerRef: UIViewController?
            stub.makeContainer = { stacks in
                let owner = UIViewController()
                owner.loadViewIfNeeded()
                let heavy = UIViewController()
                heavy.loadViewIfNeeded()
                for _ in 0..<260 { heavy.view.addSubview(UIView()) }
                owner.addChild(heavy)
                owner.view.addSubview(heavy.view)
                heavy.didMove(toParent: owner)
                for _ in 0..<80 {
                    let dummy = UIViewController()
                    owner.addChild(dummy)
                    dummy.didMove(toParent: owner)
                }
                let bar = UITabBar(frame: CGRect(x: 0, y: 780, width: 390, height: 58))
                let item = stacks[0].tabBarItem!
                bar.items = [item]
                bar.selectedItem = item
                bar.layoutIfNeeded()
                owner.view.addSubview(bar)
                capturedItem = item
                strongBar = bar
                deadBar = bar
                ownerRef = owner
                return owner
            }
            autoreleasepool {
                stub.connect()
                window.layoutIfNeeded()
                let root = nav.container!
                let tab0 = NavigationTabs.of(root, session.presenter)!.tabs.first!
                let tab0Text = tab0.childNodes.first(where: { $0.kind == "text" })!
                session.presenter.apply(wireBatch([
                    ["op": "props", "id": Int(tab0Text.id), "set": ["text": "BFSFound"]],
                ]))
                nav.resyncTabItems()
                strongBar?.layoutIfNeeded()
                XCTAssertTrue(renderedLabels(in: strongBar!).contains("BFSFound"),
                              "BFS discovery must find trailing standalone UITabBar on owner.view beside 260-view child")
                strongBar?.removeFromSuperview()
                strongBar = nil
            }
            waitFor("trailing standalone bar deallocated") { deadBar == nil }
            let item = try XCTUnwrap(capturedItem)
            item.title = "AfterBFSDealloc"
            item.badgeValue = "9"
            XCTAssertEqual(item.title, "AfterBFSDealloc")
            _ = ownerRef
            stub.makeContainer = nil
            session.destroy()
            sessions.removeAll { $0 === session }
        }

        // 2. Wrapper owning a child UITabBarController plus a freed standalone bar reclaims items into the child TBC.
        do {
            let stub = TabContainerStub()
            let (session, window) = try bootLaunch("EXACT_FIXTURE_PLAN", label: "wrapper-child-tbc-dealloc", natives: stub)
            var childTBC: UITabBarController?
            var strongAux: UITabBar?
            weak var deadAux: UITabBar?
            var capturedItem: UITabBarItem?
            stub.makeContainer = { stacks in
                let wrapper = UIViewController()
                wrapper.loadViewIfNeeded()
                let tbc = UITabBarController()
                tbc.setViewControllers(stacks, animated: false)
                wrapper.addChild(tbc)
                tbc.view.frame = wrapper.view.bounds
                wrapper.view.addSubview(tbc.view)
                tbc.didMove(toParent: wrapper)
                let aux = UITabBar(frame: CGRect(x: 0, y: 120, width: 390, height: 58))
                let item = stacks[0].tabBarItem!
                aux.items = [item]
                aux.layoutIfNeeded()
                wrapper.view.addSubview(aux)
                childTBC = tbc
                strongAux = aux
                deadAux = aux
                capturedItem = item
                return wrapper
            }
            autoreleasepool {
                stub.connect()
                window.layoutIfNeeded()
                strongAux?.removeFromSuperview()
                strongAux = nil
            }
            waitFor("wrapper aux standalone bar deallocated") { deadAux == nil }
            let item = try XCTUnwrap(capturedItem)
            let tbc = try XCTUnwrap(childTBC)
            item.title = "ChildTBCLive"
            item.badgeValue = "3"
            tbc.tabBar.setNeedsLayout()
            tbc.tabBar.layoutIfNeeded()
            let labels = renderedLabels(in: tbc.tabBar)
            XCTAssertTrue(labels.contains("ChildTBCLive") && labels.contains("3"),
                          "child UITabBarController must reclaim items when sibling standalone bar deallocates (\(labels))")
            stub.makeContainer = nil
            session.destroy()
            sessions.removeAll { $0 === session }
        }

        // 3. UITabBarController acting as delegate for an auxiliary standalone UITabBar refreshes and guards the aux bar.
        do {
            let stub = TabContainerStub()
            let (session, window) = try bootLaunch("EXACT_FIXTURE_PLAN", label: "tbc-delegate-aux-bar", natives: stub)
            let nav = session.presenter.navigationHost
            var appTBC: UITabBarController?
            var strongAux: UITabBar?
            weak var deadAux: UITabBar?
            var capturedItem: UITabBarItem?
            stub.makeContainer = { stacks in
                let tbc = UITabBarController()
                tbc.setViewControllers(stacks, animated: false)
                let aux = UITabBar(frame: CGRect(x: 0, y: 120, width: 390, height: 58))
                aux.delegate = tbc
                let item = stacks[0].tabBarItem!
                aux.items = [item]
                aux.layoutIfNeeded()
                tbc.view.addSubview(aux)
                appTBC = tbc
                strongAux = aux
                deadAux = aux
                capturedItem = item
                return tbc
            }
            autoreleasepool {
                stub.connect()
                window.layoutIfNeeded()
                let root = nav.container!
                let tab0 = NavigationTabs.of(root, session.presenter)!.tabs.first!
                let tab0Text = tab0.childNodes.first(where: { $0.kind == "text" })!
                session.presenter.apply(wireBatch([
                    ["op": "props", "id": Int(tab0Text.id), "set": ["text": "AuxSynced"]],
                ]))
                nav.resyncTabItems()
                strongAux?.layoutIfNeeded()
                XCTAssertTrue(renderedLabels(in: strongAux!).contains("AuxSynced"),
                              "auxiliary UITabBar delegated by UITabBarController must receive live updates")
                strongAux?.delegate = nil
                strongAux?.removeFromSuperview()
                strongAux = nil
            }
            waitFor("tbc-delegated aux bar deallocated") { deadAux == nil }
            let item = try XCTUnwrap(capturedItem)
            let tbc = try XCTUnwrap(appTBC)
            item.title = "AfterAuxDealloc"
            item.badgeValue = "6"
            tbc.tabBar.setNeedsLayout()
            tbc.tabBar.layoutIfNeeded()
            let labels = renderedLabels(in: tbc.tabBar)
            XCTAssertTrue(labels.contains("AfterAuxDealloc") && labels.contains("6"),
                          "owning UITabBarController must stay crash-free and live after delegated aux bar frees (\(labels))")
            stub.makeContainer = nil
            session.destroy()
            sessions.removeAll { $0 === session }
        }
    }

    func testStandaloneBarDiscoveryHandlesWideSiblingsVisiblePriorityAndOffscreenLegacyTBC() throws {
        guard let scene = hostedWindowScene() else {
            throw missing("scene", "standalone bar discovery regressions require a hosted window scene")
        }

        // 1. Direct standalone bar after 260 ordinary siblings, nested sibling container after 260-view container,
        //    and sibling child VC after 260-view child VC are all discovered cleanly.
        do {
            let win = UIWindow(windowScene: scene)
            win.frame = CGRect(x: 0, y: 0, width: 390, height: 844)
            let owner = UIViewController()
            owner.loadViewIfNeeded()
            for _ in 0..<260 { owner.view.addSubview(UIView()) }
            let directBar = UITabBar(frame: CGRect(x: 0, y: 780, width: 390, height: 58))
            let directItem = UITabBarItem(title: "Before", image: nil, tag: 0)
            directBar.items = [directItem]
            owner.view.addSubview(directBar)
            win.rootViewController = owner
            win.makeKeyAndVisible()
            directBar.layoutIfNeeded()
            NavigationHost.reconcileAcceptedHandoffItems([directItem], in: owner)
            directItem.title = "After"
            directItem.badgeValue = "9"
            directBar.setNeedsLayout()
            directBar.layoutIfNeeded()
            let directLabels = renderedLabels(in: directBar)
            XCTAssertTrue(directLabels.contains("After") && directLabels.contains("9"),
                          "direct standalone bar past 260 ordinary siblings must keep live updates (\(directLabels))")

            let ownerB1 = UIViewController()
            ownerB1.loadViewIfNeeded()
            let heavy = UIView()
            for _ in 0..<260 { heavy.addSubview(UIView()) }
            let footer = UIView()
            let footerBar = UITabBar()
            footer.addSubview(footerBar)
            ownerB1.view.addSubview(heavy)
            ownerB1.view.addSubview(footer)
            let resB1 = NavigationHost.discoverTabBars(in: ownerB1)
            XCTAssertTrue(resB1.bars.contains(where: { $0 === footerBar }),
                          "per-parent fanout cap must let sibling footerContainer bar be discovered")

            let ownerB2 = UIViewController()
            ownerB2.loadViewIfNeeded()
            let heavyVC = UIViewController()
            heavyVC.loadViewIfNeeded()
            for _ in 0..<260 { heavyVC.view.addSubview(UIView()) }
            let barVC = UIViewController()
            barVC.loadViewIfNeeded()
            let siblingBar = UITabBar()
            barVC.view.addSubview(siblingBar)
            ownerB2.addChild(heavyVC); ownerB2.view.addSubview(heavyVC.view); heavyVC.didMove(toParent: ownerB2)
            ownerB2.addChild(barVC); ownerB2.view.addSubview(barVC.view); barVC.didMove(toParent: ownerB2)
            let resB2 = NavigationHost.discoverTabBars(in: ownerB2)
            XCTAssertTrue(resB2.bars.contains(where: { $0 === siblingBar }),
                          "shared multi-VC BFS must discover sibling child VC bar before heavyVC consumes budget")
            win.isHidden = true; win.rootViewController = nil; win.windowScene = nil
        }

        // 2. Shared item between visible and hidden standalone bars binds visible bar last so live edits show visibly.
        do {
            let win = UIWindow(windowScene: scene)
            win.frame = CGRect(x: 0, y: 0, width: 390, height: 844)
            let owner = UIViewController()
            owner.loadViewIfNeeded()
            let visibleBar = UITabBar(frame: CGRect(x: 0, y: 780, width: 390, height: 58))
            let hiddenBar = UITabBar(frame: CGRect(x: 0, y: 700, width: 390, height: 58))
            hiddenBar.isHidden = true
            let item = UITabBarItem(title: "Prior", image: nil, tag: 0)
            hiddenBar.items = [item]
            visibleBar.items = [item]
            owner.view.addSubview(visibleBar)
            owner.view.addSubview(hiddenBar)
            win.rootViewController = owner
            win.makeKeyAndVisible()
            visibleBar.layoutIfNeeded()
            NavigationHost.reconcileAcceptedHandoffItems([item], in: owner)
            item.title = "Renamed"
            item.badgeValue = "7"
            visibleBar.setNeedsLayout()
            visibleBar.layoutIfNeeded()
            let visibleLabels = renderedLabels(in: visibleBar)
            XCTAssertTrue(visibleLabels.contains("Renamed") && visibleLabels.contains("7"),
                          "visible standalone bar must keep final live binding over hidden sibling bar (\(visibleLabels))")
            win.isHidden = true; win.rootViewController = nil; win.windowScene = nil
        }

        // 3. Offscreen legacy UITabBarController accepted after scratch bar dealloc repairs dangling item safely.
        do {
            let offscreenTBC = UITabBarController()
            let stack0 = UINavigationController(rootViewController: UIViewController())
            let stack1 = UINavigationController(rootViewController: UIViewController())
            stack0.tabBarItem = UITabBarItem(title: "Zero", image: nil, tag: 0)
            stack1.tabBarItem = UITabBarItem(title: "One", image: nil, tag: 1)
            offscreenTBC.setViewControllers([stack0, stack1], animated: false)
            autoreleasepool {
                let scratch = UITabBar(frame: CGRect(x: 0, y: 0, width: 390, height: 58))
                scratch.items = [stack0.tabBarItem!]
                scratch.layoutIfNeeded()
            }
            NavigationHost.reconcileAcceptedHandoffItems([stack0.tabBarItem!, stack1.tabBarItem!],
                                                         in: offscreenTBC, stacks: [stack0, stack1])
            stack0.tabBarItem.title = "SafeAfterOffscreenReconcile"
            stack0.tabBarItem.badgeValue = "4"
            XCTAssertEqual(stack0.tabBarItem.title, "SafeAfterOffscreenReconcile")
        }
    }

    func testLegacyRebindPlaceholderExpansionForeignGroupPreservationAndPlaceholderCleanupSelection() throws {
        guard #available(iOS 18.0, *) else { throw XCTSkip("UITabGroup requires iOS 18") }
        guard hostedWindowScene() != nil else { throw missing("scene", "requires hosted window scene") }

        // 1. Legacy setViewControllers override appending Account during placeholder swap keeps [A, B, Account].
        do {
            let stub = TabContainerStub()
            let (session, window) = try bootLaunch("EXACT_FIXTURE_PLAN", label: "legacy-append-override", natives: stub)
            let extraAccount = UIViewController()
            extraAccount.title = "Account"
            var destRef: AppendingLegacyTabBarController?
            var offeredStacks: [UIViewController] = []
            stub.makeContainer = { stacks in
                offeredStacks = stacks
                let dest = AppendingLegacyTabBarController(extra: extraAccount)
                dest.setViewControllers(stacks, animated: false)
                dest.enableAppending = true
                destRef = dest
                return dest
            }
            autoreleasepool { stub.connect() }
            window.layoutIfNeeded()
            let dest = try XCTUnwrap(destRef)
            let vcs = dest.viewControllers ?? []
            XCTAssertTrue(offeredStacks.allSatisfy { s in vcs.contains(where: { $0 === s }) },
                          "legacy rebind must expand placeholder in place without dropping offered stacks")
            XCTAssertTrue(vcs.contains(where: { $0 === extraAccount }),
                          "legacy rebind must preserve app-appended Account controller")
            XCTAssertEqual(vcs.count, offeredStacks.count + 1)
            stub.makeContainer = nil
            session.destroy()
            sessions.removeAll { $0 === session }
        }

        // 2. Foreign UITabGroup providing an offered stack plus an unrelated Account child stays intact on decline.
        do {
            let stub = TabContainerStub()
            let (session, window) = try bootLaunch("EXACT_SEARCH_TAB_FORMS_PLAN", label: "foreign-group-keep-account", natives: stub)
            let foreignTBC = UITabBarController()
            let accountTab = UITab(title: "Account", image: nil, identifier: "foreign.account") { _ in UIViewController() }
            var groupRef: UITabGroup?
            stub.makeContainer = { stacks in
                let group = UITabGroup(title: "Group", image: nil, identifier: "foreign.group", children: [accountTab]) { _ in stacks[0] }
                groupRef = group
                foreignTBC.setTabs([group], animated: false)
                _ = group.viewController
                return nil
            }
            autoreleasepool { stub.connect() }
            window.layoutIfNeeded()
            XCTAssertEqual(foreignTBC.tabs.count, 1)
            XCTAssertTrue(foreignTBC.tabs.first === groupRef, "foreign group holding unrelated Account must not be removed")
            XCTAssertTrue(accountTab.tabBarController === foreignTBC, "unrelated Account tab must keep foreign tabBarController")
            stub.makeContainer = nil
            session.destroy()
            sessions.removeAll { $0 === session }
        }

        // 3. clearTabsWithPlaceholder respects selection chosen by setTabs override during final cleanup.
        do {
            let homeTab = UITab(title: "Home", image: nil, identifier: "cleanup.home") { _ in UIViewController() }
            let accountTab = UITab(title: "Account", image: nil, identifier: "cleanup.account") { _ in UIViewController() }
            let tbc = CleanupSelectingTabBarController(home: homeTab, account: accountTab)
            let initial = UITab(title: "Initial", image: nil, identifier: "cleanup.initial") { _ in UIViewController() }
            tbc.setTabs([initial], animated: false)
            tbc.armed = true
            NavigationHost.clearTabsWithPlaceholder(tbc)
            XCTAssertTrue(tbc.selectedTab === accountTab,
                          "clearTabsWithPlaceholder must not overwrite Account selected by setTabs override")
        }
    }

    func testDrawnTabContainerReentryGuardsWillMoveDidMoveToSuperviewAndNestedSelect() throws {
        guard let scene = hostedWindowScene() else {
            throw missing("scene", "DrawnTabContainer tests require a hosted window scene")
        }
        let win = UIWindow(windowScene: scene)
        win.frame = CGRect(x: 0, y: 0, width: 390, height: 844)
        let host = UIViewController()
        let drawn = DrawnTabContainer()
        host.addChild(drawn)
        drawn.view.frame = host.view.bounds
        host.view.addSubview(drawn.view)
        drawn.didMove(toParent: host)
        win.rootViewController = host
        win.makeKeyAndVisible()
        host.view.layoutIfNeeded()

        // 1. Nested select(1) from outgoing viewWillDisappear during setViewControllers([X, Y]) still installs [X, Y].
        let a = ReentryChildVC()
        let b = ReentryChildVC()
        let x = ReentryChildVC()
        let y = ReentryChildVC()
        drawn.setViewControllers([a, b], selected: 0)
        var nestedRan = false
        a.onWillDisappear = {
            guard !nestedRan else { return }
            nestedRan = true
            drawn.select(1)
        }
        drawn.setViewControllers([x, y], selected: 0)
        XCTAssertTrue(nestedRan)
        XCTAssertEqual(drawn.controllers.count, 2)
        XCTAssertTrue(drawn.controllers[0] === x && drawn.controllers[1] === y)
        XCTAssertTrue(drawn.selectedViewController === x)
        XCTAssertEqual(drawn.view.subviews.count, 1)
        XCTAssertTrue(drawn.view.subviews.first === x.view)

        // 2. B.view.didMoveToSuperview calling select(C) mounts only C, then select(A) mounts only A.
        let mA = ReentryChildVC()
        let mB = ReentryChildVC()
        let mC = ReentryChildVC()
        var superviewSwitched = false
        mB.onDidMoveToSuperview = {
            guard !superviewSwitched, mB.view.superview != nil else { return }
            superviewSwitched = true
            drawn.select(2)
        }
        drawn.setViewControllers([mA, mB, mC], selected: 0)
        drawn.select(1)
        XCTAssertTrue(superviewSwitched)
        XCTAssertTrue(drawn.selectedViewController === mC)
        XCTAssertEqual(drawn.view.subviews.count, 1)
        XCTAssertTrue(drawn.view.subviews.first === mC.view)
        drawn.select(0)
        XCTAssertEqual(drawn.view.subviews.count, 1)
        XCTAssertTrue(drawn.view.subviews.first === mA.view)
        XCTAssertTrue(mA.sawSuperviewInWillAppear, "viewWillAppear must run after view is mounted in superview")

        // 3. willMove(toParent: nil) re-installing [wA, wC] keeps wA parented and mounted.
        let wA = ReentryChildVC()
        let wB = ReentryChildVC()
        let wC = ReentryChildVC()
        drawn.setViewControllers([wA, wB], selected: 0)
        var readopted = false
        wA.onWillMoveNil = {
            guard !readopted else { return }
            readopted = true
            drawn.setViewControllers([wA, wC], selected: 0)
        }
        drawn.setViewControllers([wB], selected: 0)
        XCTAssertTrue(readopted)
        XCTAssertTrue(wA.parent === drawn && wA.view.superview === drawn.view)
        XCTAssertEqual(drawn.controllers.count, 2)
        XCTAssertEqual(drawn.children.count, 2)

        // 4. Unappeared DrawnTabContainer.viewWillDisappear emits zero spurious disappearance.
        let offscreen = DrawnTabContainer()
        let child = ReentryChildVC()
        offscreen.setViewControllers([child], selected: 0)
        var spuriousDisappear = 0
        child.onWillDisappear = { spuriousDisappear += 1 }
        offscreen.beginAppearanceTransition(false, animated: false)
        offscreen.endAppearanceTransition()
        XCTAssertEqual(spuriousDisappear, 0)
        win.isHidden = true; win.rootViewController = nil; win.windowScene = nil
    }
}

private final class AppendingLegacyTabBarController: UITabBarController {
    let extra: UIViewController
    var enableAppending = false
    init(extra: UIViewController) { self.extra = extra; super.init(nibName: nil, bundle: nil) }
    @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }
    override func setViewControllers(_ viewControllers: [UIViewController]?, animated: Bool) {
        if enableAppending, let vcs = viewControllers, !vcs.contains(where: { $0 === extra }) {
            super.setViewControllers(vcs + [extra], animated: animated)
        } else {
            super.setViewControllers(viewControllers, animated: animated)
        }
    }
}

@available(iOS 18.0, *)
private final class CleanupSelectingTabBarController: UITabBarController {
    let home: UITab
    let account: UITab
    var armed = false
    init(home: UITab, account: UITab) { self.home = home; self.account = account; super.init(nibName: nil, bundle: nil) }
    @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }
    override func setTabs(_ tabs: [UITab], animated: Bool) {
        if armed, tabs.count == 1, tabs[0].identifier == "exact.handoff" {
            super.setTabs([tabs[0], home, account], animated: animated)
            selectedTab = home
            return
        }
        super.setTabs(tabs, animated: animated)
        if armed, tabs.contains(where: { $0 === account }) {
            selectedTab = account
        }
    }
}

private final class ReentryChildView: UIView {
    var onDidMoveToSuperview: (() -> Void)?
    override func didMoveToSuperview() {
        super.didMoveToSuperview()
        onDidMoveToSuperview?()
    }
}

private final class ReentryChildVC: UIViewController {
    var onWillDisappear: (() -> Void)?
    var onWillMoveNil: (() -> Void)?
    var onDidMoveToSuperview: (() -> Void)?
    var sawSuperviewInWillAppear = false
    override func loadView() {
        let v = ReentryChildView()
        v.onDidMoveToSuperview = { [weak self] in self?.onDidMoveToSuperview?() }
        view = v
    }
    override func viewWillAppear(_ animated: Bool) {
        super.viewWillAppear(animated)
        sawSuperviewInWillAppear = view.superview != nil
    }
    override func viewWillDisappear(_ animated: Bool) {
        super.viewWillDisappear(animated)
        onWillDisappear?()
    }
    override func willMove(toParent parent: UIViewController?) {
        super.willMove(toParent: parent)
        if parent == nil { onWillMoveNil?() }
    }
}

private final class StandaloneDidMoveBarOwner: UIViewController {
    let item: UITabBarItem
    let bar = UITabBar(frame: CGRect(x: 0, y: 0, width: 390, height: 58))
    var labelsInDidMove: [String] = []

    init(item: UITabBarItem) {
        self.item = item
        super.init(nibName: nil, bundle: nil)
        view.addSubview(bar)
        bar.items = [item]
        bar.selectedItem = item
        bar.layoutIfNeeded()
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError() }

    override func didMove(toParent parent: UIViewController?) {
        super.didMove(toParent: parent)
        guard parent != nil else { return }
        item.title = "InDidMove"
        item.badgeValue = "51"
        bar.setNeedsLayout()
        bar.layoutIfNeeded()
        labelsInDidMove = Self.collectLabels(in: bar)
    }

    private static func collectLabels(in view: UIView) -> [String] {
        ((view as? UILabel)?.text.map { [$0] } ?? []) + view.subviews.flatMap(collectLabels)
    }
}

@available(iOS 18.0, *)
private final class AccountReplacingTabBarController: UITabBarController {
    var replacementTab: UITab?
    override func setTabs(_ tabs: [UITab], animated: Bool) {
        super.setTabs(tabs, animated: animated)
        if tabs.count == 1, tabs[0].identifier == "exact.handoff", let replacementTab {
            self.replacementTab = nil
            super.setTabs([replacementTab], animated: false)
        }
    }
}

private final class SelectionRestoringTabBar: UITabBar {
    var selectOnRestore: UITabBarItem?
    override func setItems(_ items: [UITabBarItem]?, animated: Bool) {
        super.setItems(items, animated: animated)
        if let selectOnRestore, let items, items.contains(where: { $0 === selectOnRestore }) {
            selectedItem = selectOnRestore
        }
    }
}

private final class CountingSetViewControllersTabBarController: UITabBarController {
    var setViewControllersCallCount = 0
    var forceSelectZeroInSetViewControllers = false
    override func setViewControllers(_ viewControllers: [UIViewController]?, animated: Bool) {
        setViewControllersCallCount += 1
        super.setViewControllers(viewControllers, animated: animated)
        if forceSelectZeroInSetViewControllers, let vcs = viewControllers, !vcs.isEmpty {
            selectedIndex = 0
        }
    }
}

private final class CallbackTabBar: UITabBar {
    var onSetItemsNil: (() -> Void)?
    override func setItems(_ items: [UITabBarItem]?, animated: Bool) {
        super.setItems(items, animated: animated)
        if items == nil { onSetItemsNil?() }
    }
}

private final class RetireThenBuildBarOwner: UIViewController {
    let item: UITabBarItem
    let onRetire: () -> Void
    let onBarCreated: (UITabBar) -> Void

    init(item: UITabBarItem, onRetire: @escaping () -> Void, onBarCreated: @escaping (UITabBar) -> Void) {
        self.item = item
        self.onRetire = onRetire
        self.onBarCreated = onBarCreated
        super.init(nibName: nil, bundle: nil)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError() }

    override func viewDidLoad() {
        super.viewDidLoad()
        onRetire()
        let bar = UITabBar(frame: CGRect(x: 0, y: 0, width: 390, height: 58))
        onBarCreated(bar)
        view.addSubview(bar)
        bar.items = [item]
        bar.layoutIfNeeded()
    }
}

private final class LazyViewDidLoadBarOwner: UIViewController {
    let item: UITabBarItem
    let onBarCreated: (UITabBar) -> Void
    private var bar: UITabBar?

    init(item: UITabBarItem, onBarCreated: @escaping (UITabBar) -> Void) {
        self.item = item
        self.onBarCreated = onBarCreated
        super.init(nibName: nil, bundle: nil)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError() }

    override func viewDidLoad() {
        super.viewDidLoad()
        let bar = UITabBar(frame: CGRect(x: 0, y: 0, width: 390, height: 58))
        self.bar = bar
        onBarCreated(bar)
        view.addSubview(bar)
        bar.items = [item]
        bar.layoutIfNeeded()
    }

    override func didMove(toParent parent: UIViewController?) {
        super.didMove(toParent: parent)
        if parent != nil, let bar {
            self.bar = nil
            bar.removeFromSuperview()
        }
    }
}

private final class PreloadedBarRemovingOwner: UIViewController {
    var barToRemoveOnDidMove: UITabBar?

    override func didMove(toParent parent: UIViewController?) {
        super.didMove(toParent: parent)
        if parent != nil, let bar = barToRemoveOnDidMove {
            barToRemoveOnDidMove = nil
            bar.removeFromSuperview()
        }
    }
}

private final class EdgeWindowLeaveProbe: UIView {
    var onLeave: (() -> Void)?
    override func didMoveToWindow() {
        super.didMoveToWindow()
        if window == nil { onLeave?() }
    }
}
#endif
