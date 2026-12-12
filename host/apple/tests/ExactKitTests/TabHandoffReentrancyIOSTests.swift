#if os(iOS)
import UIKit
import XCTest
@testable import ExactKit
@testable import ExactNavigation
@testable import ExactNativeViews

/// Additional regression tests for declined scratch-bar recovery, warm-install foreign UITabs,
/// DrawnTabContainer containment/lifetime, detached reusable standalone UITabBar lifetime,
/// split-tab re-entrancy, and balanced tab lifecycle events.
final class TabHandoffReentrancyIOSTests: XCTestCase {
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

    private func bootColdLaunch(_ key: String, label: String, natives: TabContainerStub,
                                size: CGSize = CGSize(width: 402, height: 874)) throws -> (ExactSession, UIWindow) {
        let env = ProcessInfo.processInfo.environment
        let plan = try Data(contentsOf: URL(fileURLWithPath: try XCTUnwrap(env[key], "build.mjs --test --ios compiles \(key)")))
        let previousMake = NativeModuleLink.make
        NativeModuleLink.make = { natives }
        let session = ExactApp.shared.makeSession(label: label)
        NativeModuleLink.make = previousMake
        sessions.append(session)
        let view = ExactView(session: session)
        let host = UIViewController()
        let scene = UIApplication.shared.connectedScenes.first as? UIWindowScene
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
        waitFor("\(key): Exact tab controller mounted at cold launch") {
            navigation.tabController?.viewIfLoaded?.window != nil
        }
        return (session, window)
    }

    private func renderedLabels(in view: UIView) -> [String] {
        ((view as? UILabel)?.text.map { [$0] } ?? []) + view.subviews.flatMap(renderedLabels)
    }

    func testDeclinedLegacyStandaloneScratchBarReclaimsItemsWithoutWindowLeave() throws {
        let stub = TabContainerStub()
        let (session, _) = try bootColdLaunch("EXACT_FIXTURE_PLAN", label: "legacy-scratch-bar", natives: stub)
        let nav = session.presenter.navigationHost
        let tabs = try XCTUnwrap(nav.tabController)
        let selected = try XCTUnwrap(tabs.selectedViewController)
        let origItem = try XCTUnwrap(selected.tabBarItem)
        let probe = ReentryWindowLeaveProbe()
        selected.view.addSubview(probe)
        var leaves = 0
        probe.onLeave = { leaves += 1 }
        stub.makeContainer = { stacks in
            autoreleasepool {
                let scratch = UITabBar(frame: CGRect(x: 0, y: 0, width: 390, height: 58))
                scratch.items = [stacks[0].tabBarItem!]
                scratch.layoutIfNeeded()
            }
            return nil
        }
        stub.connect()
        XCTAssertEqual(leaves, 0, "untouched legacy decline with scratch UITabBar must not detach selected view")
        XCTAssertTrue(selected.tabBarItem === origItem, "reclaim must keep original UITabBarItem identity")
        origItem.title = "AfterScratchBar"
        origItem.badgeValue = "12"
        tabs.tabBar.setNeedsLayout()
        tabs.tabBar.layoutIfNeeded()
        let labels = renderedLabels(in: tabs.tabBar)
        XCTAssertTrue(labels.contains("AfterScratchBar"), "Exact tabBar must live-update reclaimed item (\(labels))")
        XCTAssertTrue(labels.contains("12"), "Exact tabBar must render badge after reclaim (\(labels))")
        stub.makeContainer = nil
    }

    func testDeclinedSixTabLegacyScratchBarKeepsMoreTabItemsSafe() throws {
        let stub = TabContainerStub()
        let (session, _) = try bootColdLaunch("EXACT_MORE_TABS_PLAN", label: "six-tab-scratch-bar", natives: stub)
        let nav = session.presenter.navigationHost
        let tabs = try XCTUnwrap(nav.tabController)
        let stacks = nav.tabPanels.compactMap { nav.tabStacks[$0] }
        XCTAssertEqual(stacks.count, 6)
        let moreItem = try XCTUnwrap(stacks[5].tabBarItem)
        stub.makeContainer = { offered in
            autoreleasepool {
                let scratch = UITabBar(frame: CGRect(x: 0, y: 0, width: 390, height: 58))
                scratch.items = [offered[5].tabBarItem!]
                scratch.layoutIfNeeded()
            }
            return nil
        }
        stub.connect()
        XCTAssertTrue(nav.tabController === tabs)
        moreItem.title = "MoreItemSafe"
        moreItem.badgeValue = "9"
        XCTAssertEqual(moreItem.title, "MoreItemSafe")
        stub.makeContainer = nil
    }

    func testDeclinedDrawnContainerRecoversScratchBarForeignUITabAndOrphanedChild() throws {
        let stub = TabContainerStub()
        let (session, _) = try bootColdLaunch("EXACT_MORE_TABS_PLAN", label: "drawn-decline-recovery", natives: stub)
        let p = session.presenter
        let nav = p.navigationHost
        let tablist = try XCTUnwrap(nav.adoptedTablist.flatMap { p.views[$0] })
        var asks = 0
        var retainedForeign: AnyObject?
        stub.makeContainer = { stacks in
            asks += 1
            if asks == 1 {
                p.apply(wireBatch([["op": "style", "id": Int(tablist.id),
                                    "style": ["appearance": "none", "written": ["appearance"]]]]))
                return nil
            }
            // Deferred retry against DrawnTabContainer:
            // 1. Lay out item 0 in a local standalone UITabBar that deallocates.
            // 2. Temporarily parent inactive stack 1 to a local UIViewController that deallocates.
            // 3. Pin stack 2 with a retained foreign UITab on iOS 18+.
            autoreleasepool {
                let scratchBar = UITabBar(frame: CGRect(x: 0, y: 0, width: 390, height: 58))
                scratchBar.items = [stacks[0].tabBarItem!]
                scratchBar.layoutIfNeeded()
                let tempParent = UIViewController()
                tempParent.addChild(stacks[1])
                stacks[1].didMove(toParent: tempParent)
            }
            if #available(iOS 18.0, *), stacks.count > 2 {
                let foreign = UITab(title: "Foreign", image: nil, identifier: "drawn-foreign") { _ in stacks[2] }
                _ = foreign.viewController
                retainedForeign = foreign
            }
            return nil
        }
        stub.connect()
        waitFor("deferred DrawnTabContainer offer ran") { asks == 2 }
        let drawn = try XCTUnwrap(nav.tabOwner as? DrawnTabContainer)
        let stacks = nav.tabPanels.compactMap { nav.tabStacks[$0] }
        XCTAssertEqual(stacks.count, 6)
        XCTAssertTrue(stacks.allSatisfy { $0.parent === drawn },
                      "every offered stack including orphaned inactive children must remain parented to DrawnTabContainer")
        if #available(iOS 18.0, *) {
            XCTAssertNil(stacks[2].tab, "foreign-pinned stack on DrawnTabContainer must be unpinned cleanly")
        }
        stacks[0].tabBarItem.title = "DrawnScratchSafe"
        stacks[0].tabBarItem.badgeValue = "7"
        XCTAssertEqual(stacks[0].tabBarItem.title, "DrawnScratchSafe")
        withExtendedLifetime(retainedForeign) {}
        stub.makeContainer = nil
    }

    func testWarmInstallDeclineWithRetainedForeignUITabDoesNotThrow() throws {
        guard #available(iOS 18.0, *) else { throw XCTSkip("UITab requires iOS 18") }
        let stub = TabContainerStub()
        let (session, _) = try bootColdLaunch("EXACT_SEARCH_TAB_FORMS_PLAN", label: "warm-foreign-uitab", natives: stub)
        let nav = session.presenter.navigationHost
        stub.makeContainer = { _ in nil }
        stub.connect()
        nav.retireTabs()
        var retainedForeign: UITab?
        stub.makeContainer = { stacks in
            let foreign = UITab(title: "WarmForeign", image: nil, identifier: "warm-foreign-id") { _ in stacks[0] }
            _ = foreign.viewController
            retainedForeign = foreign
            autoreleasepool {
                let scratch = UITabBar(frame: CGRect(x: 0, y: 0, width: 390, height: 58))
                scratch.items = [stacks[1].tabBarItem!]
                scratch.layoutIfNeeded()
            }
            return nil
        }
        nav.sync(Batch(ops: [], timers: false, motion: false, clock: nil, error: nil))
        let tabs = try XCTUnwrap(nav.tabController)
        XCTAssertEqual(tabs.tabs.count, nav.tabPanels.count)
        XCTAssertNotNil(tabs.selectedViewController?.view.window)
        let stack1 = try XCTUnwrap(nav.tabStack(1))
        stack1.tabBarItem.title = "WarmScratchSafe"
        XCTAssertEqual(stack1.tabBarItem.title, "WarmScratchSafe")
        withExtendedLifetime(retainedForeign) {}
        stub.makeContainer = nil
    }

    func testDetachedAppRetainedStandaloneBarPreservesNewItemsAndSelection() throws {
        var retainedItem: UITabBarItem?
        var keptBar: UITabBar?
        weak var weakOwner: UIViewController?
        weak var weakBar: UITabBar?
        weak var weakItem: UITabBarItem?
        weak var weakStack0: UIViewController?
        let fresh = UITabBarItem(title: "Reused", image: nil, tag: 5)
        try autoreleasepool {
            let stub = TabContainerStub()
            let (session, window) = try bootColdLaunch("EXACT_FIXTURE_PLAN", label: "detached-reused-bar", natives: stub)
            let owner = UIViewController()
            let bar = UITabBar(frame: CGRect(x: 0, y: 0, width: 390, height: 58))
            weakOwner = owner
            weakBar = bar
            keptBar = bar
            stub.makeContainer = { stacks in
                weakStack0 = stacks[0]
                let first = stacks[0].tabBarItem!
                retainedItem = first
                weakItem = first
                bar.items = [first]
                owner.view.addSubview(bar)
                bar.layoutIfNeeded()
                return owner
            }
            stub.connect()
            window.layoutIfNeeded()
            session.presenter.navigationHost.retireTabs()
            // App detaches bar from hierarchy, keeps it strongly outside any view hierarchy, and reconfigures it.
            bar.removeFromSuperview()
            bar.items = [fresh]
            bar.selectedItem = fresh
            stub.makeContainer = nil
            session.destroy()
            sessions.removeAll { $0 === session }
        }
        waitFor("old owner and stack deallocated while app retains detached bar") {
            weakOwner == nil && weakStack0 == nil
        }
        waitForMainQueue()
        XCTAssertTrue(keptBar?.items?.first === fresh, "guard must never clear items on a still-live detached bar")
        XCTAssertTrue(keptBar?.selectedItem === fresh, "guard must never clear selection on a still-live detached bar")
        autoreleasepool { keptBar = nil }
        XCTAssertNil(weakBar, "bar must deallocate as soon as app drops its reference")
        try autoreleasepool {
            let held = try XCTUnwrap(retainedItem)
            held.title = "SafeAfterBarDealloc"
            held.badgeValue = "3"
            XCTAssertEqual(held.title, "SafeAfterBarDealloc")
            retainedItem = nil
        }
        XCTAssertNil(weakItem, "retained item must deallocate cleanly")
    }

    func testWarmInstallRetireInAskTabContainerClearsPrimaryNavigation() throws {
        let stub = TabContainerStub()
        let (session, _) = try bootColdLaunch("EXACT_FIXTURE_PLAN", label: "warm-ask-retire", natives: stub)
        let nav = session.presenter.navigationHost
        stub.makeContainer = { _ in nil }
        stub.connect()
        nav.retireTabs()
        var retiredInAsk = false
        var retiredStack: UIViewController?
        var primaryNavAfterRetire: UINavigationController? = UINavigationController()
        var primaryOwnerAfterRetire: UIViewController? = UIViewController()
        var tabOwnerAfterRetire: UIViewController? = UIViewController()
        stub.makeContainer = { stacks in
            if !retiredInAsk {
                retiredInAsk = true
                retiredStack = stacks.first
                XCTAssertNotNil(nav.primaryNavigation, "warm install must have assigned primaryNavigation before askTabContainer")
                nav.retireTabs()
                primaryNavAfterRetire = nav.primaryNavigation
                primaryOwnerAfterRetire = nav.primaryOwner
                tabOwnerAfterRetire = nav.tabOwner
            }
            return nil
        }
        nav.sync(Batch(ops: [], timers: false, motion: false, clock: nil, error: nil))
        XCTAssertTrue(retiredInAsk)
        XCTAssertNil(primaryNavAfterRetire, "retireTabs inside warm askTabContainer must clear primaryNavigation")
        XCTAssertNil(primaryOwnerAfterRetire, "retireTabs inside warm askTabContainer must clear primaryOwner")
        XCTAssertNil(tabOwnerAfterRetire, "retireTabs inside warm askTabContainer must leave tabOwner nil")
        if let liveNav = nav.primaryNavigation {
            XCTAssertTrue(liveNav !== retiredStack, "any reinstalled primaryNavigation must not leak the retired stack")
            XCTAssertNotNil(nav.tabOwner, "a non-nil primaryNavigation after recovery must belong to a live tabOwner")
        }
        stub.makeContainer = nil
    }

    func testSplitTabRouteHatchNestedReinstallPreservesNewSplitEntry() throws {
        let stub = TabContainerStub()
        let (session, _) = try bootColdLaunch("EXACT_SPLIT_TABS_PLAN", label: "split-tab-reentry",
                                              natives: stub, size: CGSize(width: 1100, height: 800))
        let nav = session.presenter.navigationHost
        stub.makeContainer = { _ in nil }
        stub.connect()
        nav.retireTabs()
        var reentered = false
        stub.onRoute = { _, _, _ in
            guard !reentered else { return }
            reentered = true
            nav.retireTabs()
            nav.sync(Batch(ops: [], timers: false, motion: false, clock: nil, error: nil))
        }
        nav.sync(Batch(ops: [], timers: false, motion: false, clock: nil, error: nil))
        XCTAssertTrue(reentered, "split tab startSplit prepareRoutes routeHatch must have run")
        let firstPanel = try XCTUnwrap(nav.tabPanels.first)
        let liveSplit = try XCTUnwrap(nav.tabSplits[firstPanel],
                                      "stale outer installTabs cleanup must not delete the newer install's tabSplits entry")
        XCTAssertTrue(nav.tabStack(0) === liveSplit.controller)
        stub.onRoute = nil
        stub.makeContainer = nil
    }

    func testRetireTabsNavigationHatchInstallingSuccessorExactControllerEmitsBalancedEvent1() throws {
        let stub = TabContainerStub()
        let (session, _) = try bootColdLaunch("EXACT_FIXTURE_PLAN", label: "retire-exact-successor", natives: stub)
        let nav = session.presenter.navigationHost
        stub.makeContainer = { _ in nil }
        stub.connect()
        let firstTBC = try XCTUnwrap(nav.tabController)
        var installedSuccessor = false
        var retiredControllers: [ObjectIdentifier] = []
        stub.onTabs = { obj, event in
            if event == 1, let vc = obj as? UIViewController {
                retiredControllers.append(ObjectIdentifier(vc))
            }
        }
        stub.onNavigation = { _, built in
            if !built, !installedSuccessor {
                installedSuccessor = true
                nav.sync(Batch(ops: [], timers: false, motion: false, clock: nil, error: nil))
            }
        }
        nav.retireTabs()
        XCTAssertTrue(installedSuccessor)
        let successorTBC = try XCTUnwrap(nav.tabController)
        XCTAssertTrue(successorTBC !== firstTBC)
        XCTAssertEqual(retiredControllers, [ObjectIdentifier(firstTBC)],
                       "outgoing Exact TabController must still emit event 1 when a successor Exact TabController installs")
        stub.onNavigation = nil
        stub.onTabs = nil
        stub.makeContainer = nil
    }

    func testUnchangedColdLaunchAcceptedHandoffDoesNotEmitRedundantTabNodesChanged() throws {
        let stub = TabContainerStub()
        let (session, _) = try bootColdLaunch("EXACT_FIXTURE_PLAN", label: "no-redundant-tabnodes", natives: stub)
        let appOwner = UIViewController()
        stub.makeContainer = { _ in appOwner }
        stub.connect()
        XCTAssertTrue(session.presenter.navigationHost.tabOwner === appOwner)
        XCTAssertEqual(stub.offeredTabNodes.count, 1)
        XCTAssertTrue(stub.refreshedTabNodes.isEmpty,
                      "unchanged cold-launch accepted handoff must not call tabNodesChanged (\(stub.refreshedTabNodes))")
        stub.makeContainer = nil
    }

    func testAcceptedCustomContainerPermanentlyClearedRetiringBarLeaksNothing() throws {
        guard hostedWindowScene() != nil else { throw missing("scene", "scene-backed UITabBar retain cycle only manifests in a hosted window scene") }
        var retainedItem: UITabBarItem?
        weak var weakRetiredBar: UITabBar?
        weak var weakItem: UITabBarItem?
        try autoreleasepool {
            let stub = TabContainerStub()
            let (session, window) = try bootColdLaunch("EXACT_FIXTURE_PLAN", label: "accepted-perm-cleared-leak", natives: stub)
            let nav = session.presenter.navigationHost
            weakRetiredBar = nav.tabController?.tabBar
            let customOwner = UIViewController()
            stub.makeContainer = { stacks in
                for stack in stacks {
                    customOwner.addChild(stack)
                    stack.didMove(toParent: customOwner)
                }
                if let first = stacks.first {
                    customOwner.view.addSubview(first.view)
                    first.view.frame = customOwner.view.bounds
                }
                retainedItem = stacks[0].tabBarItem
                weakItem = stacks[0].tabBarItem
                return customOwner
            }
            stub.connect()
            window.layoutIfNeeded()
            XCTAssertTrue(nav.tabOwner === customOwner)
            let item = try XCTUnwrap(retainedItem)
            item.title = "AfterAcceptedHandoff"
            item.badgeValue = "4"
            XCTAssertEqual(item.title, "AfterAcceptedHandoff")
            stub.makeContainer = nil
            session.destroy()
            sessions.removeAll { $0 === session }
        }
        autoreleasepool { retainedItem = nil }
        waitFor("accepted handoff item and retiring tabBar deallocate without retain cycle") {
            weakItem == nil && weakRetiredBar == nil
        }
        XCTAssertNil(weakItem, "accepted handoff item must deallocate without retain cycle")
        XCTAssertNil(weakRetiredBar, "retiring tabBar must deallocate once items drop")
    }

    func testDrawnContainerOfferRetiringAfterClearingStandaloneBarProtectsRetainedItem() throws {
        var retainedItem: UITabBarItem?
        weak var weakOwned: UIViewController?
        weak var weakBar: UITabBar?
        weak var weakItem: UITabBarItem?
        try autoreleasepool {
            let stub = TabContainerStub()
            let (session, _) = try bootColdLaunch("EXACT_MORE_TABS_PLAN", label: "drawn-abort-prior-items", natives: stub)
            let p = session.presenter
            let nav = p.navigationHost
            let tablist = try XCTUnwrap(nav.adoptedTablist.flatMap { p.views[$0] })
            var asks = 0
            var retiredSecond = false
            stub.makeContainer = { stacks in
                asks += 1
                if asks == 1 {
                    p.apply(wireBatch([["op": "style", "id": Int(tablist.id),
                                        "style": ["appearance": "none", "written": ["appearance"]]]]))
                    return nil
                }
                guard asks == 2 else { return nil }
                retiredSecond = true
                let owned = UIViewController()
                let bar = UITabBar(frame: CGRect(x: 0, y: 0, width: 390, height: 58))
                weakOwned = owned
                weakBar = bar
                let item = stacks[0].tabBarItem!
                retainedItem = item
                weakItem = item
                owned.view.addSubview(bar)
                bar.items = [item]
                bar.layoutIfNeeded()
                bar.items = nil
                nav.retireTabs()
                return owned
            }
            stub.connect()
            waitFor("deferred DrawnTabContainer offer ran and retired") { retiredSecond }
            stub.makeContainer = nil
            session.destroy()
            sessions.removeAll { $0 === session }
        }
        waitFor("discarded drawn offer owner and bar deallocated") { weakOwned == nil && weakBar == nil }
        try autoreleasepool {
            let item = try XCTUnwrap(retainedItem)
            item.title = "SafeAfterDrawnAbort"
            item.badgeValue = "8"
            XCTAssertEqual(item.title, "SafeAfterDrawnAbort")
            retainedItem = nil
        }
        waitFor("retained item deallocated cleanly after drawn offer abort") { weakItem == nil }
    }

    func testDeclinedUITabOfferRestoresFirstResponderAndDeduplicatesDuplicateTabIdentifiers() throws {
        guard #available(iOS 18.0, *) else { throw XCTSkip("UITab requires iOS 18") }
        // 1. Declined cold-launch UITab offer restores first responder after placeholder swap.
        do {
            let stub = TabContainerStub()
            let (session, window) = try bootColdLaunch("EXACT_SEARCH_TAB_FORMS_PLAN", label: "uitab-first-responder", natives: stub)
            let tabs = try XCTUnwrap(session.presenter.navigationHost.tabController)
            let selectedView = try XCTUnwrap(tabs.selectedViewController?.view)
            let field = UITextField(frame: CGRect(x: 16, y: 80, width: 200, height: 40))
            selectedView.addSubview(field)
            window.layoutIfNeeded()
            XCTAssertTrue(field.becomeFirstResponder())
            XCTAssertTrue(field.isFirstResponder)
            stub.makeContainer = { _ in nil }
            stub.connect()
            XCTAssertTrue(field.isFirstResponder,
                          "declined UITab offer must restore first responder after placeholder detach/restore")
            stub.makeContainer = nil
            session.destroy()
            sessions.removeAll { $0 === session }
        }

        // 2. Colliding authored panel IDs must receive distinct, stable native UITab identifiers
        // (UITab.h uniqueness) and preserve selection when the second tab is selected across decline.
        do {
            let stub = TabContainerStub()
            let (session, _) = try bootColdLaunch("EXACT_SEARCH_TAB_FORMS_PLAN", label: "uitab-dup-ids", natives: stub)
            let p = session.presenter
            let nav = p.navigationHost
            XCTAssertGreaterThanOrEqual(nav.tabPanels.count, 2)
            p.apply(wireBatch([
                ["op": "props", "id": Int(nav.tabPanels[0]), "set": ["id": "dup-panel"], "clear": []],
                ["op": "props", "id": Int(nav.tabPanels[1]), "set": ["id": "dup-panel"], "clear": []],
            ]))
            nav.retireTabs()
            nav.sync(Batch(ops: [], timers: false, motion: false, clock: nil, error: nil))
            let tabs = try XCTUnwrap(nav.tabController)
            let beforeCount = tabs.tabs.count
            XCTAssertGreaterThanOrEqual(beforeCount, 2)
            let beforeIDs = tabs.tabs.map(\.identifier)
            XCTAssertEqual(Set(beforeIDs).count, beforeCount,
                           "makeTabs must assign unique native UITab identifiers when authored panel IDs collide")
            XCTAssertNotEqual(tabs.tabs[0].identifier, tabs.tabs[1].identifier)
            tabs.selectedTab = tabs.tabs[1]
            XCTAssertTrue(tabs.selectedTab === tabs.tabs[1])
            stub.makeContainer = { _ in nil }
            stub.connect()
            XCTAssertEqual(tabs.tabs.count, beforeCount)
            XCTAssertEqual(tabs.tabs.map(\.identifier), beforeIDs,
                           "restoreBuiltTabs must preserve stable unique native identifiers across decline")
            XCTAssertEqual(Set(tabs.tabs.map(ObjectIdentifier.init)).count, beforeCount,
                           "restoreBuiltTabs must never pass duplicate UITab instances")
            XCTAssertTrue(tabs.selectedTab === tabs.tabs[1],
                          "declined offer with colliding authored IDs must keep the second tab selected")
            stub.makeContainer = nil
        }
    }

    func testDeclinedOfferRebindsDisplacedPreOfferItemAfterTemporaryScratchBar() throws {
        var displacedItem: UITabBarItem?
        weak var weakDisplaced: UITabBarItem?
        try autoreleasepool {
            let stub = TabContainerStub()
            let (session, _) = try bootColdLaunch("EXACT_FIXTURE_PLAN", label: "displaced-prior-item", natives: stub)
            stub.makeContainer = { stacks in
                let original = stacks[0].tabBarItem!
                displacedItem = original
                weakDisplaced = original
                stacks[0].tabBarItem = UITabBarItem(title: "Replaced", image: nil, tag: 99)
                autoreleasepool {
                    let scratch = UITabBar(frame: CGRect(x: 0, y: 0, width: 390, height: 58))
                    scratch.items = [original]
                    scratch.layoutIfNeeded()
                }
                return nil
            }
            stub.connect()
            let held = try XCTUnwrap(displacedItem)
            held.title = "DisplacedStillSafe"
            held.badgeValue = "5"
            XCTAssertEqual(held.title, "DisplacedStillSafe")
            stub.makeContainer = nil
            session.destroy()
            sessions.removeAll { $0 === session }
        }
        autoreleasepool { displacedItem = nil }
        waitFor("displaced pre-offer item deallocated cleanly") { weakDisplaced == nil }
    }

    func testRetiringPlainTabDoesNotRemoveRouteMovedToSuccessorPlainTab() throws {
        let stub = TabContainerStub()
        let (session, window) = try bootColdLaunch("EXACT_MORE_TABS_PLAN", label: "plain-tab-successor", natives: stub)
        let p = session.presenter
        let nav = p.navigationHost
        let root = try XCTUnwrap(nav.container)
        let sixthTab = try XCTUnwrap(NavigationTabs.of(root, p)?.tabs.last)
        p.press(sixthTab.id)
        waitFor("sixth plain tab selected") { nav.routerTab == 5 && (nav.tabStack(5) as? PlainTab)?.route != nil }
        let oldPlain = try XCTUnwrap(nav.tabStack(5) as? PlainTab)
        let route = try XCTUnwrap(oldPlain.route)
        stub.makeContainer = { _ in nil }
        stub.connect()
        var installedSuccessor = false
        stub.onNavigation = { _, built in
            guard !built, !installedSuccessor else { return }
            installedSuccessor = true
            nav.sync(Batch(ops: [], timers: false, motion: false, clock: nil, error: nil))
        }
        nav.retireTabs()
        window.layoutIfNeeded()
        XCTAssertTrue(installedSuccessor)
        let newPlain = try XCTUnwrap(nav.tabStack(5) as? PlainTab)
        XCTAssertTrue(newPlain !== oldPlain)
        XCTAssertTrue(route.parent === newPlain, "retiring old PlainTab must not detach route from successor PlainTab")
        XCTAssertTrue(route.view.isDescendant(of: newPlain.view), "successor PlainTab must keep route view mounted")
        stub.onNavigation = nil
        stub.makeContainer = nil
    }

    func testColdNavigationHatchRetiringTabsEmitsBalancedBuiltAndRetired() throws {
        let stub = TabContainerStub()
        let (session, _) = try bootColdLaunch("EXACT_FIXTURE_PLAN", label: "cold-nav-hatch-retire", natives: stub)
        let nav = session.presenter.navigationHost
        var firstNav: AnyObject?
        var eventsForFirst: [Bool] = []
        stub.makeContainer = { _ in nil }
        stub.onNavigation = { controller, built in
            if firstNav == nil, built {
                firstNav = controller
                eventsForFirst.append(true)
                nav.retireTabs()
            } else if controller === firstNav {
                eventsForFirst.append(built)
            }
        }
        stub.connect()
        XCTAssertEqual(eventsForFirst, [true, false],
                       "retiring tabs inside cold navigationHatch(built: true) must still deliver built: false")
        stub.onNavigation = nil
        stub.makeContainer = nil
    }

    func testDeclinedOfferPreservesMoreBadgeAndRetainedUITabLiveUpdates() throws {
        guard hostedWindowScene() != nil else {
            throw missing("scene", "rendering More badge and retained UITab updates requires a hosted window scene")
        }
        // 1. Six-tab declined offer keeps UIKit's More item live in Exact's bar.
        do {
            let stub = TabContainerStub()
            let (session, window) = try bootColdLaunch("EXACT_MORE_TABS_PLAN", label: "declined-more-badge", natives: stub)
            let tabs = try XCTUnwrap(session.presenter.navigationHost.tabController)
            stub.makeContainer = { _ in nil }
            stub.connect()
            window.layoutIfNeeded()
            tabs.moreNavigationController.tabBarItem.badgeValue = "9"
            tabs.tabBar.setNeedsLayout()
            tabs.tabBar.layoutIfNeeded()
            let labels = renderedLabels(in: tabs.tabBar)
            XCTAssertTrue(labels.contains("9"), "More item badge must render after declined 6-tab offer (\(labels))")
            stub.makeContainer = nil
            session.destroy()
            sessions.removeAll { $0 === session }
        }

        // 2. Reused retained UITab after a declined offer keeps live title and badge rendering.
        if #available(iOS 18.0, *) {
            let stub = TabContainerStub()
            let (session, window) = try bootColdLaunch("EXACT_SEARCH_TAB_FORMS_PLAN", label: "declined-reused-uitab-live", natives: stub)
            let tabs = try XCTUnwrap(session.presenter.navigationHost.tabController)
            var retained0: UITab?
            stub.onTabs = { vc, event in
                if event == 0 { retained0 = (vc as? UITabBarController)?.tabs.first }
            }
            stub.makeContainer = { _ in nil }
            stub.connect()
            window.layoutIfNeeded()
            let tab0 = try XCTUnwrap(retained0)
            XCTAssertTrue(tabs.tabs.first === tab0, "retained UITab must be reused on decline")
            tab0.title = "ReusedLiveTitle"
            tab0.badgeValue = "5"
            tabs.tabBar.setNeedsLayout()
            tabs.tabBar.layoutIfNeeded()
            let labels = renderedLabels(in: tabs.tabBar)
            XCTAssertTrue(labels.contains("ReusedLiveTitle"), "reused UITab title must render live after decline (\(labels))")
            XCTAssertTrue(labels.contains("5"), "reused UITab badge must render live after decline (\(labels))")
            stub.onTabs = nil
            stub.makeContainer = nil
            session.destroy()
            sessions.removeAll { $0 === session }
        }
    }

    func testReentrantDeclineRetiringTabsRebindsDisplacedItemsOnWarmAndDrawnPaths() throws {
        // 1. Warm installTabs: replace stack item, lay out displaced item in scratch bar, retireTabs(), return nil.
        do {
            var displaced: UITabBarItem?
            weak var weakScratch: UITabBar?
            try autoreleasepool {
                let stub = TabContainerStub()
                let (session, _) = try bootColdLaunch("EXACT_FIXTURE_PLAN", label: "warm-decline-retire-displaced", natives: stub)
                let nav = session.presenter.navigationHost
                stub.makeContainer = { _ in nil }
                stub.connect()
                var hitWarm = false
                stub.makeContainer = { stacks in
                    guard !hitWarm else { return nil }
                    hitWarm = true
                    let original = stacks[0].tabBarItem!
                    stacks[0].tabBarItem = UITabBarItem(title: "WarmReplaced", image: nil, tag: 9)
                    displaced = original
                    autoreleasepool {
                        let scratch = UITabBar(frame: CGRect(x: 0, y: 0, width: 390, height: 58))
                        weakScratch = scratch
                        scratch.items = [original]
                        scratch.layoutIfNeeded()
                    }
                    nav.retireTabs()
                    return nil
                }
                nav.retireTabs()
                nav.sync(Batch(ops: [], timers: false, motion: false, clock: nil, error: nil))
                XCTAssertTrue(hitWarm)
                stub.makeContainer = nil
                session.destroy()
                sessions.removeAll { $0 === session }
            }
            waitFor("warm scratch bar deallocated") { weakScratch == nil }
            let held = try XCTUnwrap(displaced)
            held.title = "WarmRetireSafe"
            held.badgeValue = "3"
            XCTAssertEqual(held.title, "WarmRetireSafe")
            displaced = nil
        }

        // 2. DrawnTabContainer replay: replace stack item, lay out displaced item in scratch bar, retireTabs(), return nil.
        do {
            var displaced: UITabBarItem?
            weak var weakScratch: UITabBar?
            try autoreleasepool {
                let stub = TabContainerStub()
                let (session, _) = try bootColdLaunch("EXACT_MORE_TABS_PLAN", label: "drawn-decline-retire-displaced", natives: stub)
                let p = session.presenter
                let nav = p.navigationHost
                let tablist = try XCTUnwrap(nav.adoptedTablist.flatMap { p.views[$0] })
                var asks = 0
                var hitDrawn = false
                stub.makeContainer = { stacks in
                    asks += 1
                    if asks == 1 {
                        p.apply(wireBatch([["op": "style", "id": Int(tablist.id),
                                            "style": ["appearance": "none", "written": ["appearance"]]]]))
                        return nil
                    }
                    guard !hitDrawn else { return nil }
                    hitDrawn = true
                    let original = stacks[0].tabBarItem!
                    stacks[0].tabBarItem = UITabBarItem(title: "DrawnReplaced", image: nil, tag: 10)
                    displaced = original
                    autoreleasepool {
                        let scratch = UITabBar(frame: CGRect(x: 0, y: 0, width: 390, height: 58))
                        weakScratch = scratch
                        scratch.items = [original]
                        scratch.layoutIfNeeded()
                    }
                    nav.retireTabs()
                    return nil
                }
                stub.connect()
                waitFor("drawn decline+retire ran") { hitDrawn }
                stub.makeContainer = nil
                session.destroy()
                sessions.removeAll { $0 === session }
            }
            waitFor("drawn scratch bar deallocated") { weakScratch == nil }
            let held = try XCTUnwrap(displaced)
            held.title = "DrawnRetireSafe"
            held.badgeValue = "4"
            XCTAssertEqual(held.title, "DrawnRetireSafe")
            displaced = nil
        }
    }

    func testLegacyHandoffPreservesMoreSelectionAndUnloadedWrapperTabBarController() throws {
        guard hostedWindowScene() != nil else {
            throw missing("scene", "legacy destination More selection and live label updates require a hosted window scene")
        }
        // 1. Destination UITabBarController selecting More list keeps More selected and live updates after legacy handoff.
        do {
            let stub = TabContainerStub()
            let (session, window) = try bootColdLaunch("EXACT_FIXTURE_PLAN", label: "legacy-handoff-more-selected", natives: stub)
            let dest = UITabBarController()
            stub.makeContainer = { stacks in
                let extras = (0..<5).map { i -> UIViewController in
                    let vc = UIViewController()
                    vc.tabBarItem = UITabBarItem(title: "Extra\(i)", image: nil, tag: 20 + i)
                    return vc
                }
                dest.setViewControllers(stacks + extras, animated: false)
                dest.selectedViewController = dest.moreNavigationController
                return dest
            }
            stub.connect()
            window.layoutIfNeeded()
            XCTAssertTrue(dest.selectedViewController === dest.moreNavigationController,
                          "legacy handoff rebind must preserve destination More selection")
            let first = try XCTUnwrap(session.presenter.navigationHost.tabStack(0))
            first.tabBarItem.title = "MorePreserved"
            dest.tabBar.setNeedsLayout()
            dest.tabBar.layoutIfNeeded()
            let labels = renderedLabels(in: dest.tabBar)
            XCTAssertTrue(labels.contains("MorePreserved"), "destination tabBar must render live title (\(labels))")
            stub.makeContainer = nil
            session.destroy()
            sessions.removeAll { $0 === session }
        }

        // 2. Unloaded wrapper whose child UITabBarController is added in viewDidLoad() still rebinds live updates.
        do {
            let stub = TabContainerStub()
            let (session, window) = try bootColdLaunch("EXACT_FIXTURE_PLAN", label: "legacy-handoff-unloaded-wrapper", natives: stub)
            var wrapper: UnloadedTabBarWrapper?
            stub.makeContainer = { stacks in
                let created = UnloadedTabBarWrapper(stacks: stacks)
                XCTAssertNil(created.viewIfLoaded)
                wrapper = created
                return created
            }
            stub.connect()
            window.layoutIfNeeded()
            let owned = try XCTUnwrap(wrapper)
            let first = try XCTUnwrap(session.presenter.navigationHost.tabStack(0))
            first.tabBarItem.title = "WrapperLiveTitle"
            first.tabBarItem.badgeValue = "7"
            owned.tabs.tabBar.setNeedsLayout()
            owned.tabs.tabBar.layoutIfNeeded()
            let labels = renderedLabels(in: owned.tabs.tabBar)
            XCTAssertTrue(labels.contains("WrapperLiveTitle"), "unloaded wrapper UITabBarController must render live title (\(labels))")
            XCTAssertTrue(labels.contains("7"), "unloaded wrapper UITabBarController must render live badge (\(labels))")
            stub.makeContainer = nil
            session.destroy()
            sessions.removeAll { $0 === session }
        }
    }

    func testDeclinedUITabOfferPreservesCallbackKeyboardFocus() throws {
        guard #available(iOS 18.0, *) else { throw XCTSkip("UITab requires iOS 18") }
        guard hostedWindowScene() != nil else {
            throw missing("scene", "keyboard first responder arbitration requires a hosted window scene")
        }
        let stub = TabContainerStub()
        let (session, window) = try bootColdLaunch("EXACT_SEARCH_TAB_FORMS_PLAN", label: "declined-uitab-callback-focus", natives: stub)
        let tabs = try XCTUnwrap(session.presenter.navigationHost.tabController)
        let selected = try XCTUnwrap(tabs.selectedViewController)
        let fieldA = UITextField(frame: CGRect(x: 16, y: 120, width: 200, height: 36))
        let fieldB = UITextField(frame: CGRect(x: 16, y: 170, width: 200, height: 36))
        selected.view.addSubview(fieldA)
        window.addSubview(fieldB)
        XCTAssertTrue(fieldA.becomeFirstResponder())
        XCTAssertTrue(fieldA.isFirstResponder)
        stub.makeContainer = { _ in
            XCTAssertTrue(fieldB.becomeFirstResponder())
            return nil
        }
        stub.connect()
        window.layoutIfNeeded()
        XCTAssertTrue(fieldB.isFirstResponder, "declined UITab restore must preserve responder focused by callback")
        XCTAssertFalse(fieldA.isFirstResponder, "pre-offer field must not steal focus from callback responder")
        fieldA.removeFromSuperview()
        fieldB.removeFromSuperview()
        stub.makeContainer = nil
    }

    func testTeardownRechecksParentAfterSuperviewRemovalReparentsChild() throws {
        // 1. PlainTab.show(nil) must not strip a route reparented during `removeFromSuperview()`.
        do {
            let stub = TabContainerStub()
            let (session, window) = try bootColdLaunch("EXACT_MORE_TABS_PLAN", label: "plaintab-reparent-on-leave", natives: stub)
            let p = session.presenter
            let nav = p.navigationHost
            let root = try XCTUnwrap(nav.container)
            let sixthTab = try XCTUnwrap(NavigationTabs.of(root, p)?.tabs.last)
            p.press(sixthTab.id)
            waitFor("sixth plain tab mounted") { nav.routerTab == 5 && (nav.tabStack(5) as? PlainTab)?.route != nil }
            let oldPlain = try XCTUnwrap(nav.tabStack(5) as? PlainTab)
            let route = try XCTUnwrap(oldPlain.route)
            let successor = PlainTab()
            let host = UIViewController()
            host.addChild(successor)
            host.view.addSubview(successor.view)
            successor.didMove(toParent: host)
            let probe = ReentryWindowLeaveProbe()
            probe.onLeave = {
                successor.addChild(route)
                successor.view.addSubview(route.view)
                route.didMove(toParent: successor)
            }
            route.view.addSubview(probe)
            oldPlain.show(nil)
            XCTAssertTrue(route.parent === successor, "PlainTab.show(nil) must not detach route reparented on superview removal")
            XCTAssertTrue(route.view.superview === successor.view)
            probe.removeFromSuperview()
            window.layoutIfNeeded()
            session.destroy()
            sessions.removeAll { $0 === session }
        }

        // 2. DrawnTabContainer.detachRemainingControllers() must not strip a child reparented during `removeFromSuperview()`.
        do {
            let scene = UIApplication.shared.connectedScenes.first as? UIWindowScene
            let frame = CGRect(x: 0, y: 0, width: 390, height: 844)
            let win = scene.map { UIWindow(windowScene: $0) } ?? UIWindow(frame: frame)
            win.frame = frame
            let drawn = DrawnTabContainer()
            let successor = UIViewController()
            let child = UIViewController()
            let probe = ReentryWindowLeaveProbe()
            probe.onLeave = {
                successor.addChild(child)
                successor.view.addSubview(child.view)
                child.didMove(toParent: successor)
            }
            child.view.addSubview(probe)
            let root = UIViewController()
            win.rootViewController = root
            win.makeKeyAndVisible()
            root.addChild(drawn)
            root.view.addSubview(drawn.view)
            drawn.didMove(toParent: root)
            root.addChild(successor)
            root.view.addSubview(successor.view)
            successor.didMove(toParent: root)
            drawn.setViewControllers([child], selected: 0)
            drawn.view.layoutIfNeeded()
            XCTAssertTrue(child.parent === drawn)
            drawn.detachRemainingControllers()
            XCTAssertTrue(child.parent === successor, "detachRemainingControllers must not detach child reparented on superview removal")
            XCTAssertTrue(child.view.superview === successor.view)
            probe.removeFromSuperview()
            win.isHidden = true
            win.rootViewController = nil
            win.windowScene = nil
        }
    }

    func testAcceptedUITabAndWarmContainerRemovingVisibleStandaloneBarKeepsItemSafe() throws {
        guard hostedWindowScene() != nil else {
            throw missing("scene", "visible standalone UITabBar removal requires a hosted window scene")
        }
        // 1. Cold UITab-backed accepted owner mounts a visible standalone UITabBar, then removes it while staying installed.
        if #available(iOS 18.0, *) {
            let stub = TabContainerStub()
            let (session, window) = try bootColdLaunch("EXACT_SEARCH_TAB_FORMS_PLAN", label: "cold-uitab-remove-visible-bar", natives: stub)
            let owner = UIViewController()
            weak var weakBar: UITabBar?
            var retainedItem: UITabBarItem?
            try autoreleasepool {
                stub.makeContainer = { stacks in
                    let bar = UITabBar(frame: CGRect(x: 0, y: 0, width: 390, height: 58))
                    weakBar = bar
                    let item = stacks[0].tabBarItem!
                    retainedItem = item
                    bar.items = [item]
                    owner.view.addSubview(bar)
                    owner.addChild(stacks[0])
                    owner.view.addSubview(stacks[0].view)
                    stacks[0].didMove(toParent: owner)
                    return owner
                }
                stub.connect()
                window.layoutIfNeeded()
                let held = try XCTUnwrap(retainedItem)
                held.title = "VisibleBeforeRemoval"
                let bar = try XCTUnwrap(weakBar)
                bar.layoutIfNeeded()
                XCTAssertTrue(renderedLabels(in: bar).contains("VisibleBeforeRemoval"))
                bar.removeFromSuperview()
                window.layoutIfNeeded()
                stub.makeContainer = nil
            }
            waitFor("removed visible standalone bar deallocated") { weakBar == nil }
            let held = try XCTUnwrap(retainedItem)
            held.badgeValue = "3"
            held.title = "SafeAfterVisibleBarRemoval"
            XCTAssertEqual(held.title, "SafeAfterVisibleBarRemoval")
            session.destroy()
            sessions.removeAll { $0 === session }
        }

        // 2. Warm installTabs accepted owner mounts a visible standalone UITabBar, then removes it while staying installed.
        do {
            let stub = TabContainerStub()
            let (session, window) = try bootColdLaunch("EXACT_FIXTURE_PLAN", label: "warm-accept-remove-visible-bar", natives: stub)
            let nav = session.presenter.navigationHost
            stub.makeContainer = { _ in nil }
            stub.connect()
            let owner = UIViewController()
            weak var weakBar: UITabBar?
            var retainedItem: UITabBarItem?
            try autoreleasepool {
                stub.makeContainer = { stacks in
                    let bar = UITabBar(frame: CGRect(x: 0, y: 0, width: 390, height: 58))
                    weakBar = bar
                    let item = stacks[0].tabBarItem!
                    retainedItem = item
                    bar.items = [item]
                    owner.view.addSubview(bar)
                    owner.addChild(stacks[0])
                    owner.view.addSubview(stacks[0].view)
                    stacks[0].didMove(toParent: owner)
                    return owner
                }
                nav.retireTabs()
                nav.sync(Batch(ops: [], timers: false, motion: false, clock: nil, error: nil))
                window.layoutIfNeeded()
                let bar = try XCTUnwrap(weakBar)
                bar.removeFromSuperview()
                window.layoutIfNeeded()
                stub.makeContainer = nil
            }
            waitFor("warm accepted standalone bar deallocated") { weakBar == nil }
            let held = try XCTUnwrap(retainedItem)
            held.badgeValue = "4"
            held.title = "WarmSafeAfterBarRemoval"
            XCTAssertEqual(held.title, "WarmSafeAfterBarRemoval")
            session.destroy()
            sessions.removeAll { $0 === session }
        }
    }

    func testAbortedScratchBarOfferReconcilesItemsWithoutTrapping() throws {
        // Warm installTabs abort returning plain UIViewController after local scratch bar already deallocated.
        var retainedItem: UITabBarItem?
        weak var weakScratch: UITabBar?
        try autoreleasepool {
            let stub = TabContainerStub()
            let (session, _) = try bootColdLaunch("EXACT_FIXTURE_PLAN", label: "warm-abort-scratch-bar", natives: stub)
            let nav = session.presenter.navigationHost
            stub.makeContainer = { _ in nil }
            stub.connect()
            var hitWarm = false
            stub.makeContainer = { stacks in
                guard !hitWarm else { return nil }
                hitWarm = true
                let item = stacks[0].tabBarItem!
                retainedItem = item
                autoreleasepool {
                    let scratch = UITabBar(frame: CGRect(x: 0, y: 0, width: 390, height: 58))
                    weakScratch = scratch
                    scratch.items = [item]
                    scratch.layoutIfNeeded()
                }
                nav.retireTabs()
                return UIViewController()
            }
            nav.retireTabs()
            nav.sync(Batch(ops: [], timers: false, motion: false, clock: nil, error: nil))
            XCTAssertTrue(hitWarm)
            stub.makeContainer = nil
            session.destroy()
            sessions.removeAll { $0 === session }
        }
        waitFor("scratch bar deallocated") { weakScratch == nil }
        let held = try XCTUnwrap(retainedItem)
        held.title = "SafeAfterWarmAbortScratchBar"
        held.badgeValue = "5"
        XCTAssertEqual(held.title, "SafeAfterWarmAbortScratchBar")
    }

    func testLegacyDeclinedForcedRemountRestoresPreOfferFocusAndUITabDeclinePreservesCustomRotors() throws {
        guard hostedWindowScene() != nil else {
            throw missing("scene", "keyboard focus and custom rotor restoration require a hosted window scene")
        }
        // 1. Legacy decline removing selected stack's view restores pre-offer UITextField focus after forced remount.
        do {
            let stub = TabContainerStub()
            let (session, window) = try bootColdLaunch("EXACT_FIXTURE_PLAN", label: "legacy-remount-focus", natives: stub)
            let tabs = try XCTUnwrap(session.presenter.navigationHost.tabController)
            let selected = try XCTUnwrap(tabs.selectedViewController)
            let field = UITextField(frame: CGRect(x: 16, y: 120, width: 200, height: 36))
            selected.view.addSubview(field)
            XCTAssertTrue(field.becomeFirstResponder())
            XCTAssertTrue(field.isFirstResponder)
            stub.makeContainer = { stacks in
                stacks[0].view.removeFromSuperview()
                return nil
            }
            stub.connect()
            window.layoutIfNeeded()
            XCTAssertTrue(field.isFirstResponder, "forced legacy remount must restore pre-offer text field focus")
            field.removeFromSuperview()
            stub.makeContainer = nil
            session.destroy()
            sessions.removeAll { $0 === session }
        }

        // 2. Unretained UITab rebuilt on decline preserves accessibilityCustomRotors.
        if #available(iOS 18.0, *) {
            let stub = TabContainerStub()
            var session: ExactSession!
            try autoreleasepool {
                (session, _) = try bootColdLaunch("EXACT_SEARCH_TAB_FORMS_PLAN", label: "uitab-custom-rotors", natives: stub)
                stub.onTabs = { vc, event in
                    guard event == 0, let tabs = vc as? UITabBarController, tabs.tabs.count >= 2 else { return }
                    let rotor = UIAccessibilityCustomRotor(name: "Unread") { _ in nil }
                    tabs.tabs[1].accessibilityCustomRotors = [rotor]
                }
                stub.makeContainer = { _ in nil }
                stub.connect()
            }
            let tabs = try XCTUnwrap(session.presenter.navigationHost.tabController)
            let names = tabs.tabs[1].accessibilityCustomRotors?.map(\.name) ?? []
            XCTAssertEqual(names, ["Unread"], "rebuilt unretained UITab must preserve accessibilityCustomRotors")
            stub.onTabs = nil
            stub.makeContainer = nil
            session.destroy()
            sessions.removeAll { $0 === session }
        }
    }

    func testReselectSelfLate18ChildBarQueryFocusAndDrawnChildOnlyDecline() throws {
        guard let scene = hostedWindowScene() else {
            throw missing("scene", "drawn tab container and late bar handoff checks require a hosted window scene")
        }
        // 1. DrawnTabContainer A->B where A.viewWillDisappear reselects A must keep A's view mounted.
        do {
            let win = UIWindow(windowScene: scene)
            win.frame = CGRect(x: 0, y: 0, width: 320, height: 480)
            let drawn = DrawnTabContainer()
            final class ReselectSelfVC: UIViewController {
                var onDisappear: (() -> Void)?
                override func viewWillDisappear(_ animated: Bool) {
                    super.viewWillDisappear(animated)
                    let cb = onDisappear; onDisappear = nil; cb?()
                }
            }
            let vcA = ReselectSelfVC(), vcB = UIViewController()
            vcA.onDisappear = { [weak drawn] in drawn?.select(0) }
            win.rootViewController = drawn; win.makeKeyAndVisible()
            drawn.setViewControllers([vcA, vcB], selected: 0)
            win.layoutIfNeeded()
            drawn.select(1)
            win.layoutIfNeeded()
            XCTAssertTrue(drawn.selectedViewController === vcA, "reselecting A during A.viewWillDisappear must stick")
            XCTAssertTrue(vcA.view.superview === drawn.view, "reselected A must remain mounted, not blank")
            win.isHidden = true; win.rootViewController = nil; win.windowScene = nil
        }
        // 2. Late standalone UITabBar under an 18-child view inside owner after a guarded bar deallocs & 4 turns.
        if #available(iOS 18.0, *) {
            let stub = TabContainerStub()
            var session: ExactSession!
            var window: UIWindow!
            let owner = UIViewController()
            var offered: [UIViewController] = []
            try autoreleasepool {
                (session, window) = try bootColdLaunch("EXACT_SEARCH_TAB_FORMS_PLAN", label: "late-18-bar", natives: stub)
                stub.makeContainer = { stacks in
                    offered = stacks
                    let tempBar = UITabBar(frame: CGRect(x: 0, y: 0, width: 320, height: 49))
                    tempBar.items = [stacks[0].tabBarItem]
                    owner.view.addSubview(tempBar)
                    return owner
                }
                stub.connect()
            }
            // Free the initial guarded bar so RetiredTabBarDeallocGuard.deinit runs with owner: nil.
            autoreleasepool {
                owner.view.subviews.compactMap { $0 as? UITabBar }.forEach { $0.removeFromSuperview() }
            }
            let item0 = try XCTUnwrap(offered.first?.tabBarItem)
            for turn in 1...4 {
                item0.title = "M\(turn)"
                item0.badgeValue = "x\(turn)"
                let done = expectation(description: "turn-\(turn)")
                DispatchQueue.main.async { done.fulfill() }
                wait(for: [done], timeout: 2)
            }
            let wideHolder = UIView(frame: owner.view.bounds)
            for _ in 0..<18 { wideHolder.addSubview(UIView(frame: CGRect(x: 0, y: 0, width: 10, height: 10))) }
            let lateBar = UITabBar(frame: CGRect(x: 0, y: 400, width: 320, height: 49))
            lateBar.items = [item0]
            wideHolder.addSubview(lateBar)
            owner.view.addSubview(wideHolder)
            window.layoutIfNeeded()
            item0.title = "ReviewLateBar"
            item0.badgeValue = "Late9"
            lateBar.setNeedsLayout(); lateBar.layoutIfNeeded()
            let labels = renderedLabels(in: lateBar)
            XCTAssertTrue(labels.contains("ReviewLateBar"), "late 18-child bar must live-update title (\(labels))")
            XCTAssertTrue(labels.contains("Late9"), "late 18-child bar must live-update badge (\(labels))")
            lateBar.removeFromSuperview(); wideHolder.removeFromSuperview()
            stub.makeContainer = nil
            session.destroy(); sessions.removeAll { $0 === session }
        }
        // 3. Reading tabController.canBecomeFirstResponder before involuntary removeFromSuperview() still restores focus.
        do {
            let stub = TabContainerStub()
            let (session, window) = try bootColdLaunch("EXACT_FIXTURE_PLAN", label: "query-can-become-fr", natives: stub)
            let tabs = try XCTUnwrap(session.presenter.navigationHost.tabController)
            let selected = try XCTUnwrap(tabs.selectedViewController)
            let field = UITextField(frame: CGRect(x: 16, y: 120, width: 200, height: 36))
            selected.view.addSubview(field); window.layoutIfNeeded()
            XCTAssertTrue(field.becomeFirstResponder())
            stub.makeContainer = { stacks in
                _ = tabs.canBecomeFirstResponder
                stacks[0].view.removeFromSuperview()
                return nil
            }
            autoreleasepool { stub.connect() }
            window.layoutIfNeeded()
            XCTAssertTrue(field.isFirstResponder, "reading canBecomeFirstResponder before detach must not suppress focus restore")
            field.removeFromSuperview()
            stub.makeContainer = nil
            session.destroy(); sessions.removeAll { $0 === session }
        }
        // 4. Declined DrawnTabContainer with addChild-only stealing restores first responder after Exact recovery.
        do {
            let stub = TabContainerStub()
            let (session, window) = try bootColdLaunch("EXACT_FIXTURE_PLAN", label: "drawn-addchild-fr", natives: stub)
            let nav = session.presenter.navigationHost
            let drawn = DrawnTabContainer()
            let existing = nav.tabPanels.compactMap { nav.tabStacks[$0] }
            nav.tabController?.setViewControllers([], animated: false)
            for vc in existing {
                vc.willMove(toParent: nil)
                vc.viewIfLoaded?.removeFromSuperview()
                vc.removeFromParent()
            }
            nav.tabController = nil
            nav.tabOwner = drawn
            drawn.setViewControllers(existing, selected: nav.routerTab)
            window.rootViewController = drawn; window.layoutIfNeeded()
            let selected = try XCTUnwrap(drawn.selectedViewController)
            let field = UITextField(frame: CGRect(x: 16, y: 120, width: 200, height: 36))
            selected.view.addSubview(field); window.layoutIfNeeded()
            XCTAssertTrue(field.becomeFirstResponder())
            let thief = UIViewController()
            stub.makeContainer = { stacks in
                thief.addChild(stacks[0]); stacks[0].didMove(toParent: thief)
                return nil
            }
            autoreleasepool { stub.connect() }
            window.layoutIfNeeded()
            XCTAssertTrue(field.isFirstResponder, "declined DrawnTabContainer recovery after addChild-only must restore focus")
            field.removeFromSuperview()
            stub.makeContainer = nil
            session.destroy(); sessions.removeAll { $0 === session }
        }
    }

    func testFortySiblingDiscoveryUnifiedBarPriorityAndOmittedRosterDefault() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "requires hosted window scene") }

        // 1. 40 ordinary siblings without a bar finishes fallback traversal (exhausted == false) and rebinds unadopted items.
        do {
            let owner = UIViewController()
            for _ in 0..<40 { owner.view.addSubview(UIView()) }
            let item = UITabBarItem(title: "Unadopted", image: nil, tag: 0)
            let scratch = UITabBar()
            scratch.items = [item]
            scratch.layoutIfNeeded()
            let res = NavigationHost.discoverTabBars(in: owner, targetItems: [item])
            XCTAssertFalse(res.exhausted, "complete fallback over 40 ordinary siblings must clear exhausted even when item is absent")
            NavigationHost.reconcileAcceptedHandoffItems([item], in: owner)
            scratch.setItems(nil, animated: false)
            item.title = "AfterRebind"
            item.badgeValue = "9"
            XCTAssertEqual(item.title, "AfterRebind")
            XCTAssertEqual(item.badgeValue, "9")
        }

        // 2. Direct hidden bar plus 40 ordinary siblings plus visible bar behind sibling 33+ discovers and binds the visible bar last.
        do {
            let win = UIWindow(windowScene: scene)
            win.frame = CGRect(x: 0, y: 0, width: 390, height: 844)
            let owner = UIViewController()
            win.rootViewController = owner
            win.makeKeyAndVisible()
            let item = UITabBarItem(title: "Start", image: nil, tag: 0)
            let hiddenBar = UITabBar(frame: CGRect(x: 0, y: 0, width: 390, height: 49))
            hiddenBar.isHidden = true
            hiddenBar.items = [item]
            owner.view.addSubview(hiddenBar)
            for _ in 0..<40 { owner.view.addSubview(UIView()) }
            let wrapper = UIView(frame: CGRect(x: 0, y: 100, width: 390, height: 49))
            let visibleBar = UITabBar(frame: wrapper.bounds)
            visibleBar.items = [item]
            wrapper.addSubview(visibleBar)
            owner.view.addSubview(wrapper)
            owner.view.layoutIfNeeded()
            let res = NavigationHost.discoverTabBars(in: owner, targetItems: [item])
            XCTAssertFalse(res.exhausted)
            XCTAssertTrue(res.bars.contains { $0 === visibleBar }, "fallback must discover visible bar behind 33+ siblings even after hidden bar matched")
            NavigationHost.reconcileAcceptedHandoffItems([item], in: owner)
            item.title = "VisibleWins"
            item.badgeValue = "7"
            visibleBar.setNeedsLayout(); visibleBar.layoutIfNeeded()
            XCTAssertTrue(Self.renderedLabelTexts(in: visibleBar).contains("VisibleWins"))
            win.isHidden = true; win.rootViewController = nil
        }

        // 3. Visible UITabBarController keeps live updates over a hidden standalone UITabBar sharing the same item.
        do {
            let win = UIWindow(windowScene: scene)
            win.frame = CGRect(x: 0, y: 0, width: 390, height: 844)
            let owner = UIViewController()
            let tbc = UITabBarController()
            let vc = UIViewController()
            vc.tabBarItem = UITabBarItem(title: "Home", image: nil, tag: 0)
            tbc.setViewControllers([vc], animated: false)
            owner.addChild(tbc)
            tbc.view.frame = owner.view.bounds
            owner.view.addSubview(tbc.view)
            tbc.didMove(toParent: owner)
            let hiddenBar = UITabBar(frame: CGRect(x: 0, y: 0, width: 390, height: 49))
            hiddenBar.isHidden = true
            hiddenBar.items = [vc.tabBarItem!]
            owner.view.addSubview(hiddenBar)
            win.rootViewController = owner
            win.makeKeyAndVisible()
            owner.view.layoutIfNeeded()
            NavigationHost.reconcileAcceptedHandoffItems([vc.tabBarItem!], in: owner, stacks: [vc])
            vc.tabBarItem.title = "TBCWins"
            tbc.tabBar.setNeedsLayout(); tbc.tabBar.layoutIfNeeded()
            XCTAssertTrue(Self.renderedLabelTexts(in: tbc.tabBar).contains("TBCWins"))
            win.isHidden = true; win.rootViewController = nil
        }

        // 4. NativeTable.read defaults to reading slot 152 when a roster's hatches object omits `tabContainer`.
        do {
            func readTable(rosterJSON: String) throws -> NativeTable {
                let tableSize = max(Int(NativeTable.size), 256)
                let raw = UnsafeMutableRawPointer.allocate(byteCount: tableSize, alignment: 8)
                defer { raw.deallocate() }
                raw.initializeMemory(as: UInt8.self, repeating: 0, count: tableSize)
                raw.storeBytes(of: UInt32(4), toByteOffset: 0, as: UInt32.self)
                raw.storeBytes(of: UInt32(tableSize), toByteOffset: 4, as: UInt32.self)
                let dummy = UnsafeMutableRawPointer(bitPattern: 0x1000)!
                for offset in [16, 24, 32, 48, 72, 80, 88, 96, 144, 152] {
                    raw.storeBytes(of: dummy, toByteOffset: offset, as: UnsafeRawPointer.self)
                }
                return try rosterJSON.withCString { cstr in
                    raw.storeBytes(of: UnsafeRawPointer(cstr), toByteOffset: 8, as: UnsafeRawPointer.self)
                    switch NativeTable.read(UnsafeRawPointer(raw), path: "memory") {
                    case .success(let table): return table
                    case .failure(let err): throw NSError(domain: "NativeTable", code: 1, userInfo: [NSLocalizedDescriptionKey: err.message])
                    }
                }
            }
            let omitted = try readTable(rosterJSON: #"{"hatches":{"words":["alpha"]}}"#)
            XCTAssertNotNil(omitted.tabContainerHatch, "omitted tabContainer key must fall back to slot 152 for pre-capability ABI 4 modules")
            let disabled = try readTable(rosterJSON: #"{"hatches":{"words":["alpha"],"tabContainer":false}}"#)
            XCTAssertNil(disabled.tabContainerHatch, "explicit tabContainer:false must suppress slot 152")
            let enabled = try readTable(rosterJSON: #"{"hatches":{"words":["alpha"],"tabContainer":true}}"#)
            XCTAssertNotNil(enabled.tabContainerHatch, "explicit tabContainer:true must load slot 152")
        }
    }

    func testWarmDeclineForeignTabGroupDrawnContainerReentryAndLegacyPlaceholderRecovery() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "requires hosted window scene") }

        // 1. Warm decline keeps a selected foreign UITabGroup provider parented in its foreign TBC while unpinning into a fresh stack.
        if #available(iOS 18.0, *) {
            let stub = TabContainerStub()
            stub.connect()
            let foreign = UITabBarController()
            let account = UIViewController()
            var offeredZero: UIViewController?
            stub.makeContainer = { stacks in
                offeredZero = stacks[0]
                let group = UITabGroup(title: "Foreign", image: nil, identifier: "foreign-grp",
                                       children: [UITab(title: "Account", image: nil, identifier: "acct") { _ in account }]) { _ in stacks[0] }
                foreign.setTabs([group], animated: false)
                foreign.selectedTab = group
                foreign.loadViewIfNeeded()
                return nil
            }
            let (session, window) = try bootColdLaunch("EXACT_SEARCH_TAB_FORMS_PLAN", label: "warm-decline-foreign-grp", natives: stub)
            window.layoutIfNeeded()
            let original = try XCTUnwrap(offeredZero)
            XCTAssertTrue(original.parent === foreign, "selected foreign UITabGroup provider must remain parented in foreign TBC")
            XCTAssertNotNil(original.tab)
            XCTAssertFalse(session.presenter.navigationHost.tabStacks.values.contains { $0 === original },
                           "Exact must unpin the foreign-retained stack into a fresh replacement")
            stub.makeContainer = nil
            session.destroy(); sessions.removeAll { $0 === session }
        }

        // 2. DrawnTabContainer nested didMove/detach leaves zero orphaned children, ignores visibility epochs, and closes disappearance before view removal.
        do {
            let win = UIWindow(windowScene: scene)
            win.frame = CGRect(x: 0, y: 0, width: 390, height: 844)
            let drawn = DrawnTabContainer()
            win.rootViewController = drawn
            win.makeKeyAndVisible()
            var didMoveDetached = false
            let childA = DidMoveReentryChild {
                guard !didMoveDetached else { return }
                didMoveDetached = true
                drawn.detachRemainingControllers()
            }
            let childB = UIViewController()
            drawn.setViewControllers([childA, childB], selected: 0)
            XCTAssertTrue(didMoveDetached)
            XCTAssertTrue(drawn.children.isEmpty, "nested detachRemainingControllers inside didMove(toParent:) must leave zero orphaned children")
            XCTAssertNil(childA.parent)
            XCTAssertNil(childB.parent)

            let out = DisappearReselectChild()
            let other = UIViewController()
            drawn.setViewControllers([out, other], selected: 0)
            out.onSuperviewRemoved = { [weak drawn] in drawn?.select(0) }
            drawn.select(1)
            XCTAssertGreaterThanOrEqual(out.didDisappearCount, 1,
                                        "finishDisappearing must end appearance transition before removing view so reselect in didMoveToSuperview does not drop viewDidDisappear")
            win.isHidden = true; win.rootViewController = nil
        }

        // 3. Legacy UITabBarController subclass appending Account keeps selectedIndex=1 and preserves custom More item image & accessibilityIdentifier.
        do {
            let tbc = AppendAccountLegacyTBC()
            let vcs = (0..<6).map { i -> UIViewController in
                let vc = UIViewController()
                vc.tabBarItem = UITabBarItem(title: "T\(i)", image: nil, tag: i)
                return vc
            }
            tbc.setViewControllers(vcs, animated: false)
            tbc.selectedIndex = 1
            let customMore = UITabBarItem(title: nil, image: UIImage(systemName: "calendar"), tag: 0)
            customMore.accessibilityIdentifier = "custom-more-cal"
            tbc.moreNavigationController.tabBarItem = customMore
            tbc.loadViewIfNeeded()
            NavigationHost.reconcileAcceptedHandoffItems(vcs.compactMap(\.tabBarItem), in: tbc, stacks: vcs)
            XCTAssertTrue(tbc.selectedViewController === vcs[1], "legacy placeholder recovery must preserve selected B (index 1) instead of shifting onto Account")
            XCTAssertEqual(tbc.moreNavigationController.tabBarItem?.accessibilityIdentifier, "custom-more-cal")
            XCTAssertNotNil(tbc.moreNavigationController.tabBarItem?.image)
        }
    }

    private static func renderedLabelTexts(in root: UIView) -> [String] {
        var result: [String] = []
        var stack: [UIView] = [root]
        while let v = stack.popLast() {
            if let label = v as? UILabel, let text = label.text { result.append(text) }
            stack.append(contentsOf: v.subviews)
        }
        return result
    }
}

private final class DidMoveReentryChild: UIViewController {
    let onDidMove: () -> Void
    init(_ onDidMove: @escaping () -> Void) { self.onDidMove = onDidMove; super.init(nibName: nil, bundle: nil) }
    @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }
    override func didMove(toParent parent: UIViewController?) {
        super.didMove(toParent: parent)
        if parent != nil { onDidMove() }
    }
}

private final class DisappearReselectChild: UIViewController {
    var didDisappearCount = 0
    var onSuperviewRemoved: (() -> Void)?
    private final class WatchView: UIView {
        var onRemoved: (() -> Void)?
        override func didMoveToSuperview() {
            super.didMoveToSuperview()
            if superview == nil {
                let cb = onRemoved; onRemoved = nil; cb?()
            }
        }
    }
    override func loadView() {
        let v = WatchView()
        v.onRemoved = { [weak self] in self?.onSuperviewRemoved?() }
        view = v
    }
    override func viewDidDisappear(_ animated: Bool) {
        super.viewDidDisappear(animated)
        didDisappearCount += 1
    }
}

private final class AppendAccountLegacyTBC: UITabBarController {
    let account: UIViewController = {
        let vc = UIViewController()
        vc.tabBarItem = UITabBarItem(title: "Account", image: nil, tag: 99)
        return vc
    }()
    override func setViewControllers(_ viewControllers: [UIViewController]?, animated: Bool) {
        var list = viewControllers ?? []
        if !list.contains(where: { $0 === account }) { list.append(account) }
        super.setViewControllers(list, animated: animated)
    }
}

private final class UnloadedTabBarWrapper: UIViewController {
    let tabs = UITabBarController()

    init(stacks: [UIViewController]) {
        super.init(nibName: nil, bundle: nil)
        tabs.setViewControllers(stacks, animated: false)
        tabs.loadViewIfNeeded()
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError() }

    override func viewDidLoad() {
        super.viewDidLoad()
        addChild(tabs)
        tabs.view.frame = view.bounds
        tabs.view.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        view.addSubview(tabs.view)
        tabs.didMove(toParent: self)
    }
}

private final class ReentryWindowLeaveProbe: UIView {
    var onLeave: (() -> Void)?
    override func didMoveToWindow() {
        super.didMoveToWindow()
        if window == nil {
            let callback = onLeave
            onLeave = nil
            callback?()
        }
    }
}
#endif
