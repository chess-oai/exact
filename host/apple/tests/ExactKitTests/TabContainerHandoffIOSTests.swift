#if os(iOS)
import UIKit
import XCTest
@testable import ExactKit
@testable import ExactNavigation
@testable import ExactNativeViews

/// Focused cold-launch `tabContainer` handoff, `UITab` association, `UITabBarItem` lifetime,
/// and re-entrancy regression tests.
final class TabContainerHandoffIOSTests: XCTestCase {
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

    private func bootColdLaunch(_ key: String, label: String, natives: TabContainerStub) throws -> (ExactSession, UIWindow) {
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
        let frame = CGRect(x: 0, y: 0, width: 402, height: 874)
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

    private func journal(_ session: ExactSession, _ needle: String) throws -> Int {
        let data = Data(session.agent(#"{"op":"logs","since":0}"#).utf8)
        let json = try XCTUnwrap(try JSONSerialization.jsonObject(with: data) as? [String: Any])
        let lines = try XCTUnwrap(json["lines"] as? [String])
        return lines.filter { $0.contains(needle) }.count
    }

    private func tapTab(_ session: ExactSession, _ testId: String) throws {
        let target = try XCTUnwrap(session.presenter.views.values.first { $0.props["testId"] == testId })
        session.presenter.press(target.id)
    }

    func testHasTabContainerHatchFalseDoesNotDetachOrRebuildBuiltTabs() throws {
        guard #available(iOS 18.0, *) else { throw XCTSkip("UITab requires iOS 18") }
        let stub = TabContainerStub()
        stub.hasTabContainerHatchOverride = false
        var tabsEvent0 = 0
        stub.onTabs = { _, event in
            if event == 0 { tabsEvent0 += 1 }
        }
        let (session, _) = try bootColdLaunch("EXACT_SEARCH_TAB_FORMS_PLAN", label: "no-tab-hatches", natives: stub)
        let nav = session.presenter.navigationHost
        let tabs = try XCTUnwrap(nav.tabController)
        let originalTabs = tabs.tabs
        let selected = try XCTUnwrap(tabs.selectedViewController)
        let probe = HandoffWindowLeaveProbe()
        selected.view.addSubview(probe)
        var leaves = 0
        probe.onLeave = { leaves += 1 }
        stub.connect()
        XCTAssertEqual(tabsEvent0, 1, "tabs(_:) event 0 must still fire when tabContainer(_:) is not overridden")
        XCTAssertEqual(leaves, 0, "selected view must not leave window when hasTabContainerHatch is false")
        XCTAssertNotNil(selected.view.window)
        XCTAssertEqual(tabs.tabs.count, originalTabs.count)
        for (before, after) in zip(originalTabs, tabs.tabs) {
            XCTAssertTrue(before === after, "UITab object identity must be preserved when hasTabContainerHatch is false")
        }
    }

    func testDeclinedHandoffKeepsAFacesDrawnTitleAndSpokenName() throws {
        guard #available(iOS 18.0, *) else { throw XCTSkip("UITab requires iOS 18") }
        let stub = TabContainerStub()
        let (session, _) = try bootColdLaunch("EXACT_TAB_FACES_PLAN", label: "declined-faces", natives: stub)
        let nav = session.presenter.navigationHost
        let tabs = try XCTUnwrap(nav.tabController)
        stub.makeContainer = { _ in
            // A face that changed while Exact's tabs were detached: the restore writes each
            // face again, not the stack's title.
            nav.tabItems = nav.tabItems.map { $0 + "|changed" }
            return nil
        }
        stub.connect()
        XCTAssertEqual(tabs.tabs.count, 5)
        XCTAssertEqual(tabs.tabs[1].title, "", "an image-only tab keeps drawing no title after the handoff")
        XCTAssertEqual(tabs.tabs[1].accessibilityLabel, "Agent", "and keeps the name it speaks")
        XCTAssertEqual(tabs.tabs[3].title, "Notes", "a text-only tab keeps the name it draws")
        XCTAssertEqual(tabs.tabs[4].title, "", "an image-only search tab keeps no title")
        XCTAssertEqual(tabs.tabs[4].accessibilityLabel, "Search")
    }

    func testRetainedUITabAtOfferAndSynchronousNewUITabAdoption() throws {
        guard #available(iOS 18.0, *) else { throw XCTSkip("UITab requires iOS 18") }
        do {
            let stub = TabContainerStub()
            let (session, _) = try bootColdLaunch("EXACT_SEARCH_TAB_FORMS_PLAN", label: "retained-offer", natives: stub)
            var retained: UITab?
            var offeredTab: UITab?
            var asked = false
            stub.onTabs = { controller, event in
                if event == 0 { retained = (controller as? UITabBarController)?.selectedTab }
            }
            stub.makeContainer = { stacks in
                asked = true
                offeredTab = stacks[0].tab
                return nil
            }
            stub.connect()
            XCTAssertTrue(asked)
            XCTAssertNil(offeredTab, "offered stack must not remain pinned to a retained UITab")
            XCTAssertTrue(session.presenter.navigationHost.tabController?.selectedTab === retained,
                          "declined handoff restores Exact's retained UITab cleanly")
            withExtendedLifetime((session, retained)) {}
            session.destroy()
            sessions.removeAll { $0 === session }
        }

        do {
            let stub = TabContainerStub()
            var session: ExactSession!
            weak var retired: UITabBarController?
            try autoreleasepool {
                let (booted, _) = try bootColdLaunch("EXACT_SEARCH_TAB_FORMS_PLAN", label: "retained-adopt", natives: stub)
                session = booted
                retired = booted.presenter.navigationHost.tabController
            }
            var retained: UITab?
            stub.onTabs = { controller, event in
                if event == 0 { retained = (controller as? UITabBarController)?.selectedTab }
            }
            stub.makeContainer = { stacks in
                let appTabs = UITabBarController()
                appTabs.setTabs(stacks.enumerated().map { i, vc in
                    UITab(title: "App-\(i)", image: nil, identifier: "app-retained-\(i)") { _ in vc }
                }, animated: false)
                return appTabs
            }
            autoreleasepool { stub.connect() }
            let nav = session.presenter.navigationHost
            let appTabs = try XCTUnwrap(nav.tabOwner as? UITabBarController)
            XCTAssertEqual(appTabs.tabs.count, nav.tabPanels.count)
            XCTAssertNotNil(appTabs.selectedViewController?.viewIfLoaded?.window)
            XCTAssertNil(retired, "retiring TabController deallocated")
            withExtendedLifetime((session, retained)) {}
            stub.onTabs = nil
            stub.makeContainer = nil
            session.destroy()
            sessions.removeAll { $0 === session }
        }
    }

    func testDeclinedSynchronousForeignUITabAdoptionBothLocalAndRetained() throws {
        guard #available(iOS 18.0, *) else { throw XCTSkip("UITab requires iOS 18") }
        do {
            let stub = TabContainerStub()
            var session: ExactSession!
            try autoreleasepool {
                (session, _) = try bootColdLaunch("EXACT_SEARCH_TAB_FORMS_PLAN", label: "local-foreign-tab", natives: stub)
            }
            stub.makeContainer = { stacks in
                let scratch = UITabBarController()
                scratch.setTabs(stacks.enumerated().map { i, vc in
                    UITab(title: "Scratch-\(i)", image: nil, identifier: "scratch-\(i)") { _ in vc }
                }, animated: false)
                scratch.loadViewIfNeeded()
                return nil
            }
            stub.connect()
            XCTAssertNotNil(session.presenter.navigationHost.tabController?.selectedViewController?.view.window)
            session.destroy()
            sessions.removeAll { $0 === session }
        }

        do {
            let stub = TabContainerStub()
            var session: ExactSession!
            try autoreleasepool {
                (session, _) = try bootColdLaunch("EXACT_SEARCH_TAB_FORMS_PLAN", label: "retained-foreign-tab", natives: stub)
            }
            let intermediate = UITabBarController()
            stub.makeContainer = { stacks in
                intermediate.setTabs(stacks.enumerated().map { i, vc in
                    UITab(title: "Foreign-\(i)", image: nil, identifier: "foreign-\(i)") { _ in vc }
                }, animated: false)
                intermediate.loadViewIfNeeded()
                return nil
            }
            stub.connect()
            XCTAssertNotNil(session.presenter.navigationHost.tabController?.selectedViewController?.view.window)
            withExtendedLifetime(intermediate) {}
            session.destroy()
            sessions.removeAll { $0 === session }
        }

        do {
            let stub = TabContainerStub()
            var session: ExactSession!
            try autoreleasepool {
                (session, _) = try bootColdLaunch("EXACT_SEARCH_TAB_FORMS_PLAN", label: "retained-foreign-uitab", natives: stub)
            }
            let intermediate = UITabBarController()
            var stolenTab: UITab?
            stub.makeContainer = { stacks in
                let tabs = stacks.enumerated().map { i, vc in
                    UITab(title: "Stolen-\(i)", image: nil, identifier: "stolen-\(i)") { _ in vc }
                }
                stolenTab = tabs.last
                intermediate.setTabs(tabs, animated: false)
                intermediate.loadViewIfNeeded()
                return nil
            }
            stub.connect()
            XCTAssertNotNil(session.presenter.navigationHost.tabController?.selectedViewController?.view.window)
            withExtendedLifetime((intermediate, stolenTab)) {}
            session.destroy()
            sessions.removeAll { $0 === session }
        }
    }

    func testRetainedItemCrashFreeAfterAbortDirectRetireAndAppTabControllerDealloc() throws {
        // Aborted handoff in event 1 protects retained item even after Exact's TabController deallocates.
        do {
            let stub = TabContainerStub()
            var session: ExactSession!
            weak var retired: UITabBarController?
            weak var retiredBar: UITabBar?
            var retainedItem: UITabBarItem?
            weak var weakItem: UITabBarItem?
            try autoreleasepool {
                let (booted, _) = try bootColdLaunch("EXACT_FIXTURE_PLAN", label: "abort-item", natives: stub)
                session = booted
                retired = booted.presenter.navigationHost.tabController
                retiredBar = retired?.tabBar
            }
            let nav = session.presenter.navigationHost
            var asked = 0
            stub.onTabs = { controller, event in
                if event == 0, retainedItem == nil {
                    retainedItem = (controller as? UITabBarController)?.selectedViewController?.tabBarItem
                    weakItem = retainedItem
                }
                if event == 1, asked == 1 { nav.retireTabs() }
            }
            stub.makeContainer = { _ in asked += 1; return asked == 1 ? UIViewController() : nil }
            autoreleasepool { stub.connect() }
            XCTAssertNil(retired, "aborted Exact TabController must deallocate")
            XCTAssertNotNil(retainedItem)
            autoreleasepool {
                retainedItem?.title = "AbortRetained"
                retainedItem?.badgeValue = "3"
                XCTAssertEqual(retainedItem?.title, "AbortRetained")
            }
            stub.onTabs = nil
            stub.makeContainer = nil
            autoreleasepool {
                session.destroy()
                sessions.removeAll { $0 === session }
                session = nil
                retainedItem = nil
            }
            waitForMainQueue("retired tabBar dealloc guard drains")
            XCTAssertNil(weakItem, "retained item must not leak")
            XCTAssertNil(retiredBar, "anchored retired tabBar must deallocate once item releases")
        }

        // Direct retireTabs() without replayTabs protects retained item and releases bar cleanly.
        do {
            let stub = TabContainerStub()
            var session: ExactSession!
            weak var retired: UITabBarController?
            weak var retiredBar: UITabBar?
            var retainedItem: UITabBarItem?
            weak var weakItem: UITabBarItem?
            try autoreleasepool {
                let (booted, _) = try bootColdLaunch("EXACT_FIXTURE_PLAN", label: "direct-retire-item", natives: stub)
                session = booted
                retired = booted.presenter.navigationHost.tabController
                retiredBar = retired?.tabBar
                retainedItem = retired?.selectedViewController?.tabBarItem
                weakItem = retainedItem
            }
            autoreleasepool { session.presenter.navigationHost.retireTabs() }
            XCTAssertNil(retired, "directly retired TabController must deallocate")
            XCTAssertNotNil(retainedItem)
            autoreleasepool {
                retainedItem?.title = "DirectRetire"
                XCTAssertEqual(retainedItem?.title, "DirectRetire")
            }
            autoreleasepool {
                session.destroy()
                sessions.removeAll { $0 === session }
                session = nil
                retainedItem = nil
            }
            waitForMainQueue("direct retire tabBar dealloc guard drains")
            XCTAssertNil(weakItem)
            XCTAssertNil(retiredBar)
        }

        // App UITabBarController adopts stacks, then session.destroy() deallocates it; retained item stays safe.
        do {
            let stub = TabContainerStub()
            var session: ExactSession!
            weak var appTBC: UITabBarController?
            weak var appBar: UITabBar?
            var retainedItem: UITabBarItem?
            weak var weakItem: UITabBarItem?
            try autoreleasepool {
                (session, _) = try bootColdLaunch("EXACT_FIXTURE_PLAN", label: "app-tbc-dealloc", natives: stub)
            }
            stub.makeContainer = { stacks in
                let bar = UITabBarController()
                bar.setViewControllers(stacks, animated: false)
                appTBC = bar
                appBar = bar.tabBar
                retainedItem = stacks[0].tabBarItem
                weakItem = retainedItem
                return bar
            }
            autoreleasepool { stub.connect() }
            XCTAssertNotNil(appTBC)
            stub.makeContainer = nil
            autoreleasepool {
                session.destroy()
                sessions.removeAll { $0 === session }
                session = nil
            }
            XCTAssertNil(appTBC, "app UITabBarController must deallocate after session.destroy()")
            XCTAssertNotNil(retainedItem)
            autoreleasepool {
                retainedItem?.title = "AfterAppTBCDealloc"
                XCTAssertEqual(retainedItem?.title, "AfterAppTBCDealloc")
            }
            waitForMainQueue("app tabBar dealloc guard anchors bar onto retained item")
            autoreleasepool {
                retainedItem?.title = "AfterRunLoopAnchor"
                XCTAssertEqual(retainedItem?.title, "AfterRunLoopAnchor")
            }
            autoreleasepool { retainedItem = nil }
            waitFor("retained item and app UITabBar deallocated") { weakItem == nil && appBar == nil }
        }
    }

    func testReentrantNoOpSyncDuringUITabHandoffDoesNotRebuildOrDoubleOffer() throws {
        guard #available(iOS 18.0, *) else { throw XCTSkip("UITab requires iOS 18") }
        let stub = TabContainerStub()
        let (session, _) = try bootColdLaunch("EXACT_SEARCH_TAB_FORMS_PLAN", label: "sync-built-handoff", natives: stub)
        let nav = session.presenter.navigationHost
        let app = UIViewController()
        var asked = 0
        var ended = 0
        stub.onTabs = { _, event in if event == 3 { ended += 1 } }
        stub.makeContainer = { _ in
            asked += 1
            if asked == 1 {
                nav.sync(Batch(ops: [], timers: false, motion: false, clock: nil, error: nil))
            }
            return app
        }
        stub.connect()
        XCTAssertEqual(asked, 1, "no-op sync inside tabContainer on UITab path must not trigger a second offer")
        XCTAssertEqual(ended, 0, "no-op sync inside tabContainer must not emit spurious event 3")
        XCTAssertTrue(nav.tabOwner === app)
        XCTAssertEqual(try journal(session, "tabs: tabs changed outside Exact"), 0)
        stub.onTabs = nil
        stub.makeContainer = nil
    }

    func testRetirementDuringPlaceholderSwapDoesNotOfferEmptyStacks() throws {
        guard #available(iOS 18.0, *) else { throw XCTSkip("UITab requires iOS 18") }
        // Direct `replayTabs()` aborts without offering stacks and leaves `tabContainerAsked == false`.
        do {
            let stub = TabContainerStub()
            let (session, _) = try bootColdLaunch("EXACT_SEARCH_TAB_FORMS_PLAN", label: "placeholder-retire-direct", natives: stub)
            let nav = session.presenter.navigationHost
            let selected = try XCTUnwrap(nav.tabController?.selectedViewController)
            let probe = HandoffWindowLeaveProbe()
            selected.view.addSubview(probe)
            XCTAssertNotNil(probe.window)
            var offeredCounts: [Int] = []
            var leaves = 0
            probe.onLeave = {
                leaves += 1
                nav.retireTabs()
            }
            stub.makeContainer = { stacks in
                offeredCounts.append(stacks.count)
                return nil
            }
            stub.onHatchesConnected = nil
            stub.connect()
            nav.replayTabs()
            XCTAssertEqual(leaves, 1)
            XCTAssertTrue(offeredCounts.isEmpty, "direct replayTabs aborted during placeholder swap must not offer stacks (\(offeredCounts))")
            XCTAssertFalse(nav.tabContainerAsked, "retired host must not leave tabContainerAsked set")
            XCTAssertNil(nav.tabOwner)
            stub.makeContainer = nil
            session.destroy()
            sessions.removeAll { $0 === session }
        }

        // Full `replayHatches()` (where `reportCovers()` may trigger a fresh `installTabs()`) must
        // never deliver a 0-stack offer from the retired container.
        do {
            let stub = TabContainerStub()
            let (session, _) = try bootColdLaunch("EXACT_SEARCH_TAB_FORMS_PLAN", label: "placeholder-retire-full", natives: stub)
            let nav = session.presenter.navigationHost
            let selected = try XCTUnwrap(nav.tabController?.selectedViewController)
            let probe = HandoffWindowLeaveProbe()
            selected.view.addSubview(probe)
            XCTAssertNotNil(probe.window)
            var offeredCounts: [Int] = []
            var leaves = 0
            probe.onLeave = {
                leaves += 1
                nav.retireTabs()
            }
            stub.makeContainer = { stacks in
                offeredCounts.append(stacks.count)
                return nil
            }
            stub.connect()
            XCTAssertEqual(leaves, 1)
            XCTAssertFalse(offeredCounts.contains(0), "retirement during placeholder swap must never offer empty stacks (\(offeredCounts))")
            XCTAssertTrue(offeredCounts.allSatisfy { $0 == 3 }, "any post-retirement rebuild must offer all 3 live stacks (\(offeredCounts))")
            stub.makeContainer = nil
            session.destroy()
            sessions.removeAll { $0 === session }
        }
    }

    func testSingletonContainerReacceptedDuringViewDidLoadStaysMounted() throws {
        let stub = TabContainerStub()
        let (session, _) = try bootColdLaunch("EXACT_FIXTURE_PLAN", label: "singleton-reaccept", natives: stub)
        let nav = session.presenter.navigationHost
        let shared = RetiringOnLoadContainer {
            nav.retireTabs()
            nav.sync(Batch(ops: [], timers: false, motion: false, clock: nil, error: nil))
        }
        var asked = 0
        stub.makeContainer = { _ in asked += 1; return shared }
        stub.connect()
        XCTAssertEqual(asked, 2)
        XCTAssertTrue(nav.tabOwner === shared)
        XCTAssertNotNil(shared.parent, "re-adopted singleton container must remain contained")
        XCTAssertNotNil(shared.viewIfLoaded?.window, "re-adopted singleton container must remain in window")
        stub.makeContainer = nil
    }

    func testReentrantRetirementDuringOwnerWindowLeaveEmitsEvent3OnceAndKeepsSuccessor() throws {
        let stub = TabContainerStub()
        let (session, _) = try bootColdLaunch("EXACT_FIXTURE_PLAN", label: "owner-leave-retire", natives: stub)
        let nav = session.presenter.navigationHost
        let probe = HandoffWindowLeaveProbe()
        var asks = 0
        var ends = 0
        let first = UIViewController()
        let next = UIViewController()
        stub.makeContainer = { _ in asks += 1; return asks == 1 ? first : next }
        stub.onTabs = { _, code in if code == 3 { ends += 1 } }
        stub.connect()
        first.view.addSubview(probe)
        probe.onLeave = {
            nav.retireTabs()
            nav.sync(Batch(ops: [], timers: false, motion: false, clock: nil, error: nil))
        }
        nav.retireTabs()
        XCTAssertEqual(ends, 1, "only the outgoing container must emit event 3")
        XCTAssertTrue(nav.tabOwner === next, "re-entrant successor must remain tabOwner")
        XCTAssertNotNil(next.parent)
        XCTAssertNotNil(next.viewIfLoaded?.window)
        stub.onTabs = nil
        stub.makeContainer = nil
    }

    func testWarmInstallBuiltCallbackRetiringSelfEmitsEvent0AndEvent1() throws {
        let stub = TabContainerStub()
        let (session, _) = try bootColdLaunch("EXACT_FIXTURE_PLAN", label: "warm-built-retire", natives: stub)
        let nav = session.presenter.navigationHost
        stub.makeContainer = { _ in nil }
        stub.connect()
        nav.retireTabs()
        var original: UIViewController?
        var trace: [UInt32] = []
        stub.onTabs = { obj, event in
            guard let c = obj as? UIViewController else { return }
            if event == 0, original == nil {
                original = c
                trace.append(event)
                nav.retireTabs()
            } else if c === original {
                trace.append(event)
            }
        }
        nav.sync(Batch(ops: [], timers: false, motion: false, clock: nil, error: nil))
        XCTAssertEqual(trace, [0, 1], "retiring inside warm built callback must deliver both built and retired events")
        stub.onTabs = nil
        stub.makeContainer = nil
    }

    func testLegacyDeclinedMorePreservesNilCustomizableAndNavTabUnderMore() throws {
        // Declined 6-tab steal preserves customizableViewControllers == nil.
        do {
            let stub = TabContainerStub()
            let (session, _) = try bootColdLaunch("EXACT_MORE_TABS_PLAN", label: "nil-custom-more", natives: stub)
            let tabs = try XCTUnwrap(session.presenter.navigationHost.tabController)
            tabs.customizableViewControllers = nil
            XCTAssertNil(tabs.customizableViewControllers)
            let thief = UIViewController()
            stub.makeContainer = { stacks in
                thief.addChild(stacks[0])
                stacks[0].didMove(toParent: thief)
                return nil
            }
            stub.connect()
            XCTAssertNil(tabs.customizableViewControllers, "More customization must remain disabled after declined restore")
            session.destroy()
            sessions.removeAll { $0 === session }
        }

        // UINavigationController tab under More ("tab-five") survives declined steal and accepted handoff.
        do {
            let stub = TabContainerStub()
            let (session, window) = try bootColdLaunch("EXACT_MORE_TABS_PLAN", label: "nav-under-more-decline", natives: stub)
            let nav = session.presenter.navigationHost
            let tabs = try XCTUnwrap(nav.tabController)
            try tapTab(session, "tab-five")
            waitFor("tab-five selected under More") { nav.routerTab == 4 }
            let thief = UIViewController()
            stub.makeContainer = { stacks in
                thief.addChild(stacks[0])
                stacks[0].didMove(toParent: thief)
                return nil
            }
            stub.connect()
            window.layoutIfNeeded()
            waitFor("tab-five stayed selected and primaryNavigation is live") {
                nav.routerTab == 4 && nav.primaryNavigation != nil && nav.tabController === tabs
            }
            XCTAssertTrue(nav.primaryNavigation === nav.more || nav.primaryNavigation === nav.tabStack(4))
            session.destroy()
            sessions.removeAll { $0 === session }
        }

        do {
            let stub = TabContainerStub()
            let (session, window) = try bootColdLaunch("EXACT_MORE_TABS_PLAN", label: "nav-under-more-accept", natives: stub)
            let nav = session.presenter.navigationHost
            try tapTab(session, "tab-five")
            waitFor("tab-five selected under More before accept") { nav.routerTab == 4 }
            let appOwner = UIViewController()
            var adoptedNav: UINavigationController?
            stub.makeContainer = { stacks in
                let target = stacks[4]
                adoptedNav = target as? UINavigationController
                appOwner.addChild(target)
                target.view.frame = appOwner.view.bounds
                appOwner.view.addSubview(target.view)
                target.didMove(toParent: appOwner)
                return appOwner
            }
            stub.connect()
            window.layoutIfNeeded()
            let tabFiveNav = try XCTUnwrap(adoptedNav)
            waitFor("accepted More nav tab rehomed routes back to its own stack") {
                nav.tabOwner === appOwner && nav.primaryNavigation === tabFiveNav && !tabFiveNav.viewControllers.isEmpty
            }
            stub.makeContainer = nil
            session.destroy()
            sessions.removeAll { $0 === session }
        }
    }

    func testEvent3ReacceptingSameAppContainerKeepsItMounted() throws {
        let stub = TabContainerStub()
        let (session, _) = try bootColdLaunch("EXACT_FIXTURE_PLAN", label: "event3-reaccept", natives: stub)
        let nav = session.presenter.navigationHost
        let shared = UIViewController()
        var reaccepted = false
        stub.makeContainer = { _ in shared }
        stub.onTabs = { _, event in
            if event == 3, !reaccepted {
                reaccepted = true
                nav.sync(Batch(ops: [], timers: false, motion: false, clock: nil, error: nil))
            }
        }
        stub.connect()
        XCTAssertTrue(nav.tabOwner === shared)
        nav.retireTabs()
        XCTAssertTrue(reaccepted)
        XCTAssertTrue(nav.tabOwner === shared, "re-accepted app container must remain tabOwner")
        XCTAssertNotNil(shared.parent, "re-accepted app container must not be detached by outgoing retireTabs")
        XCTAssertNotNil(shared.viewIfLoaded?.window, "re-accepted app container must stay in the window")
        stub.onTabs = nil
        stub.makeContainer = nil
    }

    func testDeclinedHandoffPreservesRouterTabSelectionMadeDuringOffer() throws {
        for key in ["EXACT_SEARCH_TAB_FORMS_PLAN", "EXACT_FIXTURE_PLAN"] {
            let stub = TabContainerStub()
            let (session, _) = try bootColdLaunch(key, label: "offer-select-\(key)", natives: stub)
            let nav = session.presenter.navigationHost
            let tabs = try XCTUnwrap(nav.tabController)
            let root = try XCTUnwrap(nav.container)
            let secondTab = try XCTUnwrap(NavigationTabs.of(root, session.presenter)?.tabs.dropFirst().first)
            var pressedInOffer = false
            stub.makeContainer = { stacks in
                pressedInOffer = true
                session.presenter.press(secondTab.id)
                XCTAssertEqual(nav.routerTab, 1, "\(key): router moved to tab 1 during offer")
                // Also steal stack 0 on legacy path so rebuild path exercises selection restore.
                if key == "EXACT_FIXTURE_PLAN" {
                    let thief = UIViewController()
                    thief.addChild(stacks[0])
                    stacks[0].didMove(toParent: thief)
                }
                return nil
            }
            stub.connect()
            XCTAssertTrue(pressedInOffer)
            XCTAssertEqual(nav.routerTab, 1, "\(key): declined handoff must not revert routerTab")
            XCTAssertTrue(tabs.selectedViewController === nav.tabStack(1),
                          "\(key): UIKit selection must match routerTab after decline")
            if #available(iOS 18.0, *), !tabs.tabs.isEmpty {
                XCTAssertEqual(tabs.selectedTab?.identifier, tabs.tabs[1].identifier)
            }
            stub.makeContainer = nil
            session.destroy()
            sessions.removeAll { $0 === session }
        }
    }

    func testDeclinedForeignRetainedUITabNeverReplacesAuthoredIdentifiers() throws {
        guard #available(iOS 18.0, *) else { throw XCTSkip("UITab requires iOS 18") }
        for foreignID in ["foreign-0", "sibling-collision"] {
            let stub = TabContainerStub()
            var session: ExactSession!
            try autoreleasepool {
                (session, _) = try bootColdLaunch("EXACT_SEARCH_TAB_FORMS_PLAN", label: "foreign-id-\(foreignID)", natives: stub)
            }
            let nav = session.presenter.navigationHost
            let tabs = try XCTUnwrap(nav.tabController)
            let originalIDs = tabs.tabs.map(\.identifier)
            XCTAssertGreaterThanOrEqual(originalIDs.count, 2)
            let chosenForeignID = foreignID == "sibling-collision" ? originalIDs[1] : foreignID
            var retainedForeign: UITab?
            stub.makeContainer = { stacks in
                let foreign = UITab(title: "Foreign", image: nil, identifier: chosenForeignID) { _ in stacks[0] }
                _ = foreign.viewController
                retainedForeign = foreign
                return nil
            }
            stub.connect()
            let restoredIDs = tabs.tabs.map(\.identifier)
            XCTAssertEqual(restoredIDs, originalIDs, "\(foreignID): Exact must restore its authored identifiers, never foreign \(chosenForeignID)")
            XCTAssertEqual(Set(restoredIDs).count, restoredIDs.count, "\(foreignID): restored identifiers must remain unique")
            withExtendedLifetime(retainedForeign) {}
            stub.makeContainer = nil
            session.destroy()
            sessions.removeAll { $0 === session }
        }
    }

    func testUnpinningNavigationHatchRetirementDoesNotPolluteHost() throws {
        guard #available(iOS 18.0, *) else { throw XCTSkip("UITab requires iOS 18") }
        let stub = TabContainerStub()
        let (session, _) = try bootColdLaunch("EXACT_SEARCH_TAB_FORMS_PLAN", label: "unpin-nav-retire", natives: stub)
        let nav = session.presenter.navigationHost
        var retained: UITab?
        var retiredDuringUnpin = false
        var asked = 0
        stub.onTabs = { controller, event in
            if event == 0 { retained = (controller as? UITabBarController)?.selectedTab }
        }
        stub.onNavigation = { _, built in
            if built, retained != nil, !retiredDuringUnpin {
                retiredDuringUnpin = true
                nav.retireTabs()
            }
        }
        stub.makeContainer = { _ in
            asked += 1
            return nil
        }
        stub.onHatchesConnected = nil
        stub.connect()
        nav.replayTabs()
        XCTAssertTrue(retiredDuringUnpin, "navigationHatch(built: true) during unpin must have run")
        XCTAssertEqual(asked, 0, "retired host must not invoke tabContainer")
        XCTAssertNil(nav.tabOwner)
        XCTAssertTrue(nav.tabPanels.isEmpty)
        XCTAssertTrue(nav.tabStacks.isEmpty, "stale replacement must not be written into retired tabStacks")
        XCTAssertFalse(nav.tabContainerAsked, "retired host must not leave tabContainerAsked true")
        withExtendedLifetime(retained) {}
        stub.onNavigation = nil
        stub.onTabs = nil
        stub.makeContainer = nil
    }

    func testLegacyDeclineAfterLocalScratchTabControllerDoesNotTrap() throws {
        let stub = TabContainerStub()
        var session: ExactSession!
        try autoreleasepool {
            (session, _) = try bootColdLaunch("EXACT_FIXTURE_PLAN", label: "legacy-scratch-decline", natives: stub)
        }
        let nav = session.presenter.navigationHost
        let tabs = try XCTUnwrap(nav.tabController)
        stub.makeContainer = { stacks in
            autoreleasepool {
                let scratch = UITabBarController()
                if #available(iOS 18.0, *) {
                    scratch.setTabs(stacks.enumerated().map { i, vc in
                        UITab(title: "Scratch-\(i)", image: nil, identifier: "legacy-scratch-\(i)") { _ in vc }
                    }, animated: false)
                } else {
                    scratch.setViewControllers(stacks, animated: false)
                }
                scratch.loadViewIfNeeded()
                scratch.view.layoutIfNeeded()
            }
            return nil
        }
        stub.connect()
        XCTAssertNotNil(tabs.selectedViewController?.view.window)
        let first = try XCTUnwrap(nav.tabStack(0))
        first.tabBarItem.title = "MutatedAfterLegacyScratch"
        XCTAssertEqual(first.tabBarItem.title, "MutatedAfterLegacyScratch")
        stub.makeContainer = nil
    }

    func testStandaloneCustomUITabBarDeallocationLeavesRetainedItemCrashFree() throws {
        var retainedItem: UITabBarItem?
        weak var weakOwner: UIViewController?
        weak var weakBar: UITabBar?
        weak var weakItem: UITabBarItem?
        try autoreleasepool {
            let stub = TabContainerStub()
            let (session, window) = try bootColdLaunch("EXACT_FIXTURE_PLAN", label: "standalone-bar-lifetime", natives: stub)
            let owner = UIViewController()
            let bar = UITabBar(frame: CGRect(x: 0, y: 0, width: 390, height: 58))
            weakOwner = owner
            weakBar = bar
            stub.makeContainer = { stacks in
                let first = stacks[0].tabBarItem!
                retainedItem = first
                weakItem = first
                owner.addChild(stacks[0])
                owner.view.addSubview(stacks[0].view)
                stacks[0].didMove(toParent: owner)
                bar.items = [first]
                owner.view.addSubview(bar)
                bar.layoutIfNeeded()
                return owner
            }
            stub.connect()
            window.layoutIfNeeded()
            stub.makeContainer = nil
            session.destroy()
            sessions.removeAll { $0 === session }
            self.window?.isHidden = true
            self.window?.rootViewController = nil
            self.window?.windowScene = nil
            self.window = nil
        }
        waitFor("standalone custom container deallocated after session destroy") { weakOwner == nil }
        waitForMainQueue()
        try autoreleasepool {
            let held = try XCTUnwrap(retainedItem)
            held.title = "AfterCustomBarOwnerGone"
            held.badgeValue = "99"
            XCTAssertEqual(held.title, "AfterCustomBarOwnerGone")
            XCTAssertEqual(held.badgeValue, "99")
            retainedItem = nil
        }
        waitFor("item and anchored standalone bar deallocate cleanly with no retain cycle") {
            weakItem == nil && weakBar == nil
        }
    }

    func testWarmInstallNavigationHatchRetirementDoesNotCrash() throws {
        let stub = TabContainerStub()
        let (session, _) = try bootColdLaunch("EXACT_FIXTURE_PLAN", label: "warm-nav-retire", natives: stub)
        let nav = session.presenter.navigationHost
        stub.connect()
        nav.retireTabs()
        var retiredDuringMake = false
        weak var abortedNav: AnyObject?
        var abortedEvents: [Bool] = []
        stub.onNavigation = { controller, built in
            if built, !retiredDuringMake {
                retiredDuringMake = true
                abortedNav = controller
                abortedEvents.append(built)
                nav.retireTabs()
                return
            }
            if controller === abortedNav {
                abortedEvents.append(built)
            }
        }
        nav.sync(Batch(ops: [], timers: false, motion: false, clock: nil, error: nil))
        XCTAssertTrue(retiredDuringMake, "warm install must have hit navigationHatch(built: true)")
        XCTAssertEqual(abortedEvents, [true, false], "aborted stack must be retired cleanly without continuing installTabs")
        XCTAssertEqual(nav.tabPanels.count, nav.tabStacks.count, "host tab tables must stay consistent after aborted warm install")
        XCTAssertFalse(nav.tabStacks.values.contains(where: { $0 === abortedNav }), "aborted stack must never be published into tabStacks")
        stub.onNavigation = nil
    }

    func testRetiringNavigationHatchInstallingSuccessorDoesNotFireStaleEvent3() throws {
        let stub = TabContainerStub()
        let (session, _) = try bootColdLaunch("EXACT_FIXTURE_PLAN", label: "retire-nav-successor", natives: stub)
        let nav = session.presenter.navigationHost
        let firstOwner = UIViewController()
        let successorOwner = UIViewController()
        var offerCount = 0
        var eventsAfterSuccessor: [UInt32] = []
        var installedSuccessor = false
        stub.makeContainer = { _ in
            offerCount += 1
            return offerCount == 1 ? firstOwner : successorOwner
        }
        stub.onTabsEvent = { _, event, _ in
            if installedSuccessor { eventsAfterSuccessor.append(event) }
        }
        stub.connect()
        XCTAssertTrue(nav.tabOwner === firstOwner)
        stub.onNavigation = { _, built in
            if !built, !installedSuccessor {
                installedSuccessor = true
                nav.sync(Batch(ops: [], timers: false, motion: false, clock: nil, error: nil))
            }
        }
        nav.retireTabs()
        XCTAssertTrue(installedSuccessor)
        XCTAssertTrue(nav.tabOwner === successorOwner, "successor container must remain live tabOwner")
        XCTAssertNotNil(successorOwner.parent)
        XCTAssertFalse(eventsAfterSuccessor.contains(3), "stale event 3 must not invalidate successor (\(eventsAfterSuccessor))")
        stub.onNavigation = nil
        stub.onTabsEvent = nil
        stub.makeContainer = nil
    }

    func testAcceptedOfferSelectionChangeNotifiesNewAppContainer() throws {
        for key in ["EXACT_SEARCH_TAB_FORMS_PLAN", "EXACT_FIXTURE_PLAN"] {
            let stub = TabContainerStub()
            let (session, _) = try bootColdLaunch(key, label: "accept-select-\(key)", natives: stub)
            let nav = session.presenter.navigationHost
            let root = try XCTUnwrap(nav.container)
            let secondTab = try XCTUnwrap(NavigationTabs.of(root, session.presenter)?.tabs.dropFirst().first)
            let appOwner = UIViewController()
            var selectEvents: [Int] = []
            stub.onTabsEvent = { _, event, index in
                if event == 2 { selectEvents.append(index) }
            }
            stub.makeContainer = { _ in
                session.presenter.press(secondTab.id)
                XCTAssertEqual(nav.routerTab, 1)
                return appOwner
            }
            stub.connect()
            XCTAssertTrue(nav.tabOwner === appOwner)
            XCTAssertEqual(nav.routerTab, 1)
            XCTAssertEqual(selectEvents, [1], "\(key): accepted app container must receive event 2 for selection change during offer")
            stub.onTabsEvent = nil
            stub.makeContainer = nil
            session.destroy()
            sessions.removeAll { $0 === session }
        }
    }

    func testDeclinedMoreOrderAndCustomizableViewControllersSurviveForeignUITabUnpin() throws {
        guard #available(iOS 18.0, *) else { throw XCTSkip("UITab requires iOS 18") }
        let stub = TabContainerStub()
        let (session, window) = try bootColdLaunch("EXACT_MORE_TABS_PLAN", label: "more-order-unpin", natives: stub)
        let nav = session.presenter.navigationHost
        let tabs = try XCTUnwrap(nav.tabController)
        let original = try XCTUnwrap(tabs.viewControllers)
        XCTAssertGreaterThan(original.count, 5)
        let reordered = [original[5], original[1], original[2], original[3], original[4], original[0]]
        tabs.setViewControllers(reordered, animated: false)
        tabs.customizableViewControllers = [original[0], original[5]]
        var retainedForeign: UITab?
        stub.makeContainer = { stacks in
            let foreign = UITab(title: "ForeignPin", image: nil, identifier: "foreign-more-pin") { _ in stacks[0] }
            _ = foreign.viewController
            retainedForeign = foreign
            return nil
        }
        stub.connect()
        window.layoutIfNeeded()
        let replacement0 = try XCTUnwrap(nav.tabStack(0))
        XCTAssertTrue(replacement0 !== original[0], "retained foreign UITab must unpin stack 0")
        let restored = try XCTUnwrap(tabs.viewControllers)
        let expectedOrder = [original[5], original[1], original[2], original[3], original[4], replacement0]
        XCTAssertEqual(restored.map(ObjectIdentifier.init), expectedOrder.map(ObjectIdentifier.init),
                       "declined restore must preserve More tab ordering with unpinned replacement")
        let restoredCustom = try XCTUnwrap(tabs.customizableViewControllers)
        XCTAssertEqual(restoredCustom.map(ObjectIdentifier.init), [replacement0, original[5]].map(ObjectIdentifier.init),
                       "customizableViewControllers must remap discarded stack to its replacement")
        withExtendedLifetime(retainedForeign) {}
        stub.makeContainer = nil
    }

    func testDetachFromParentRedetachesAfterReadoptAndReretire() throws {
        let stub = TabContainerStub()
        let (session, window) = try bootColdLaunch("EXACT_FIXTURE_PLAN", label: "detach-redetach", natives: stub)
        let nav = session.presenter.navigationHost
        let holder = UIViewController()
        let probe = HandoffWindowLeaveProbe()
        var triggered = false
        stub.makeContainer = { _ in holder }
        stub.connect()
        XCTAssertTrue(nav.tabOwner === holder)
        holder.view.addSubview(probe)
        window.layoutIfNeeded()
        probe.onLeave = {
            guard !triggered else { return }
            triggered = true
            nav.sync(Batch(ops: [], timers: false, motion: false, clock: nil, error: nil))
            XCTAssertTrue(nav.tabOwner === holder)
            nav.retireTabs()
        }
        nav.retireTabs()
        XCTAssertTrue(triggered)
        XCTAssertNil(nav.tabOwner)
        XCTAssertNil(holder.parent, "re-retired container must not remain parented")
        XCTAssertNil(holder.viewIfLoaded?.superview, "re-retired container view must not remain stuck onscreen")
        stub.makeContainer = nil
    }

    func testReacceptInWillMoveToParentNilKeepsViewInWindow() throws {
        let stub = TabContainerStub()
        let (session, _) = try bootColdLaunch("EXACT_FIXTURE_PLAN", label: "willmove-reaccept", natives: stub)
        let nav = session.presenter.navigationHost
        var reaccepted = false
        let owner = WillMoveReacceptContainer {
            guard !reaccepted else { return }
            reaccepted = true
            nav.sync(Batch(ops: [], timers: false, motion: false, clock: nil, error: nil))
        }
        stub.makeContainer = { _ in owner }
        stub.connect()
        XCTAssertTrue(nav.tabOwner === owner)
        nav.retireTabs()
        XCTAssertTrue(reaccepted)
        XCTAssertTrue(nav.tabOwner === owner)
        XCTAssertNotNil(owner.parent)
        XCTAssertNotNil(owner.view.window, "reaccepted container must keep its view mounted in the window")
        stub.makeContainer = nil
    }

    func testDeclinedMorePlaceholderSwapSuccessorDoesNotInheritOldMore() throws {
        let stub = TabContainerStub()
        let (session, _) = try bootColdLaunch("EXACT_MORE_TABS_PLAN", label: "more-swap-successor", natives: stub)
        let nav = session.presenter.navigationHost
        let selected = try XCTUnwrap(nav.tabController?.selectedViewController)
        let probe = HandoffWindowLeaveProbe()
        selected.view.addSubview(probe)
        let thief = UIViewController()
        let successor = UIViewController()
        var asks = 0
        probe.onLeave = {
            nav.retireTabs()
            nav.sync(Batch(ops: [], timers: false, motion: false, clock: nil, error: nil))
        }
        stub.makeContainer = { stacks in
            asks += 1
            if asks == 1 {
                thief.addChild(stacks[1])
                stacks[1].didMove(toParent: thief)
                return nil
            }
            return successor
        }
        stub.connect()
        XCTAssertTrue(nav.tabOwner === successor)
        XCTAssertNil(nav.tabController)
        XCTAssertNil(nav.more, "app-owned successor must not inherit discarded controller's More")
        stub.makeContainer = nil
    }

    func testStandaloneBarMovedToOffscreenControllerPreservesItemsAndSelection() throws {
        var retainedItem: UITabBarItem?
        weak var weakFirst: UIViewController?
        weak var weakBar: UITabBar?
        weak var weakItem: UITabBarItem?
        var secondOwner: UIViewController? = UIViewController()
        let fresh = UITabBarItem(title: "Moved", image: nil, tag: 9)
        var movedBar: UITabBar?
        try autoreleasepool {
            let stub = TabContainerStub()
            let (session, window) = try bootColdLaunch("EXACT_FIXTURE_PLAN", label: "offscreen-bar-move", natives: stub)
            let firstOwner = UIViewController()
            let bar = UITabBar(frame: CGRect(x: 0, y: 0, width: 390, height: 58))
            weakFirst = firstOwner
            weakBar = bar
            movedBar = bar
            stub.makeContainer = { stacks in
                let first = stacks[0].tabBarItem!
                retainedItem = first
                weakItem = first
                bar.items = [first]
                firstOwner.view.addSubview(bar)
                bar.layoutIfNeeded()
                return firstOwner
            }
            stub.connect()
            window.layoutIfNeeded()
            session.presenter.navigationHost.retireTabs()
            bar.removeFromSuperview()
            secondOwner?.view.addSubview(bar)
            bar.items = [fresh]
            bar.selectedItem = fresh
            stub.makeContainer = nil
            session.destroy()
            sessions.removeAll { $0 === session }
        }
        waitFor("original owner deallocated") { weakFirst == nil }
        waitForMainQueue()
        XCTAssertTrue(movedBar?.items?.first === fresh, "moving bar to offscreen controller must preserve items")
        XCTAssertTrue(movedBar?.selectedItem === fresh, "moving bar to offscreen controller must preserve selection")
        autoreleasepool {
            movedBar = nil
            secondOwner = nil
        }
        waitForMainQueue()
        try autoreleasepool {
            let held = try XCTUnwrap(retainedItem)
            held.title = "AfterSecondOwnerGone"
            XCTAssertEqual(held.title, "AfterSecondOwnerGone")
            retainedItem = nil
        }
        waitFor("item and moved standalone bar deallocate cleanly") { weakItem == nil && weakBar == nil }
    }

    func testCachedTabBarSubclassDeallocatesWithoutRetainCycle() throws {
        var retainedItem: UITabBarItem?
        weak var weakOwner: UIViewController?
        weak var weakBar: UITabBar?
        weak var weakItem: UITabBarItem?
        try autoreleasepool {
            let stub = TabContainerStub()
            let (session, window) = try bootColdLaunch("EXACT_FIXTURE_PLAN", label: "cached-bar-cycle", natives: stub)
            let owner = UIViewController()
            let bar = CachedTabBar(frame: CGRect(x: 0, y: 0, width: 390, height: 58))
            weakOwner = owner
            weakBar = bar
            stub.makeContainer = { stacks in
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
            stub.makeContainer = nil
            session.destroy()
            sessions.removeAll { $0 === session }
        }
        waitFor("owner and cached subclass bar deallocate without waiting on item") {
            weakOwner == nil && weakBar == nil
        }
        try autoreleasepool {
            let held = try XCTUnwrap(retainedItem)
            held.title = "CachedBarSafe"
            XCTAssertEqual(held.title, "CachedBarSafe")
            retainedItem = nil
        }
        waitFor("retained item deallocates cleanly") { weakItem == nil }
    }

    func testCustomContainerRemovingBarInDidMoveToWindowKeepsItemSafe() throws {
        var retainedItem: UITabBarItem?
        weak var weakOwner: UIViewController?
        weak var weakBar: UITabBar?
        weak var weakItem: UITabBarItem?
        try autoreleasepool {
            let stub = TabContainerStub()
            let (session, window) = try bootColdLaunch("EXACT_FIXTURE_PLAN", label: "remove-bar-on-leave", natives: stub)
            let owner = RemovingBarOnLeaveContainer()
            weakOwner = owner
            weakBar = owner.bar
            stub.makeContainer = { stacks in
                let first = stacks[0].tabBarItem!
                retainedItem = first
                weakItem = first
                owner.install(first)
                return owner
            }
            stub.connect()
            window.layoutIfNeeded()
            session.presenter.navigationHost.retireTabs()
            XCTAssertNil(owner.bar, "didMoveToWindow removed and dropped standalone bar")
            stub.makeContainer = nil
            session.destroy()
            sessions.removeAll { $0 === session }
        }
        waitFor("container deallocated after removing bar in didMoveToWindow") { weakOwner == nil }
        waitForMainQueue()
        try autoreleasepool {
            let held = try XCTUnwrap(retainedItem)
            held.title = "RemovedOnLeaveSafe"
            held.badgeValue = "5"
            XCTAssertEqual(held.title, "RemovedOnLeaveSafe")
            retainedItem = nil
        }
        waitFor("item and standalone bar deallocate cleanly") { weakItem == nil && weakBar == nil }
    }

    func testRetainedUITabWithDeclinedLocalScratchTabControllerDoesNotTrap() throws {
        guard #available(iOS 18.0, *) else { throw XCTSkip("UITab requires iOS 18") }
        let stub = TabContainerStub()
        let (session, _) = try bootColdLaunch("EXACT_SEARCH_TAB_FORMS_PLAN", label: "retained-scratch-decline", natives: stub)
        let nav = session.presenter.navigationHost
        let tabs = try XCTUnwrap(nav.tabController)
        var retained: UITab?
        stub.onTabs = { controller, event in
            if event == 0 { retained = (controller as? UITabBarController)?.selectedTab }
        }
        stub.makeContainer = { stacks in
            autoreleasepool {
                let scratch = UITabBarController()
                scratch.setTabs(stacks.enumerated().map { i, vc in
                    UITab(title: "Scratch-\(i)", image: nil, identifier: "retained-scratch-\(i)") { _ in vc }
                }, animated: false)
                scratch.loadViewIfNeeded()
                scratch.view.layoutIfNeeded()
            }
            return nil
        }
        stub.connect()
        XCTAssertTrue(tabs.selectedTab === retained)
        XCTAssertNotNil(tabs.selectedViewController?.view.window)
        let first = try XCTUnwrap(nav.tabStack(0))
        first.tabBarItem.title = "MutatedAfterRetainedScratch"
        XCTAssertEqual(first.tabBarItem.title, "MutatedAfterRetainedScratch")
        withExtendedLifetime(retained) {}
        stub.onTabs = nil
        stub.makeContainer = nil
    }

    func testMoreSetRoutesReentryInstallingSuccessorKeepsSuccessorMore() throws {
        let stub = TabContainerStub()
        let (session, window) = try bootColdLaunch("EXACT_MORE_TABS_PLAN", label: "more-setroutes-successor", natives: stub)
        let nav = session.presenter.navigationHost
        try tapTab(session, "tab-five")
        waitFor("tab-five selected under More") { nav.routerTab == 4 && nav.more != nil }
        let originalMore = try XCTUnwrap(nav.more)
        var asks = 0
        var reentered = false
        stub.makeContainer = { _ in
            asks += 1
            return asks == 1 ? UIViewController() : nil
        }
        stub.onRoute = { _, _, targetNav in
            guard asks == 1, !reentered, targetNav === nav.tabStack(4) else { return }
            reentered = true
            nav.retireTabs()
            nav.sync(Batch(ops: [], timers: false, motion: false, clock: nil, error: nil))
        }
        stub.connect()
        window.layoutIfNeeded()
        XCTAssertTrue(reentered, "More setRoutes routeHatch re-entry must have run")
        XCTAssertNotNil(nav.tabController, "successor Exact 6-tab controller must remain installed")
        XCTAssertNotNil(nav.more, "successor 6-tab controller must keep its More controller")
        XCTAssertFalse(nav.more === originalMore)
        stub.onRoute = nil
        stub.makeContainer = nil
    }

    func testAcceptedContainerSelectionInViewDidLoadEmitsEvent2Once() throws {
        let stub = TabContainerStub()
        let (session, _) = try bootColdLaunch("EXACT_FIXTURE_PLAN", label: "viewdidload-select-once", natives: stub)
        let nav = session.presenter.navigationHost
        let root = try XCTUnwrap(nav.container)
        let secondTab = try XCTUnwrap(NavigationTabs.of(root, session.presenter)?.tabs.dropFirst().first)
        var selectEvents: [Int] = []
        stub.onTabsEvent = { _, event, index in
            if event == 2 { selectEvents.append(index) }
        }
        let owner = RetiringOnLoadContainer {
            session.presenter.press(secondTab.id)
        }
        stub.makeContainer = { _ in owner }
        stub.connect()
        XCTAssertTrue(nav.tabOwner === owner)
        XCTAssertEqual(nav.routerTab, 1)
        XCTAssertEqual(selectEvents, [1], "selection during accepted container viewDidLoad must deliver event 2 once")
        stub.onTabsEvent = nil
        stub.makeContainer = nil
    }

    func testDeferredOfferRetriesAfterDrawnTabContainerInstall() throws {
        let stub = TabContainerStub()
        let (session, _) = try bootColdLaunch("EXACT_MORE_TABS_PLAN", label: "deferred-drawn-retry", natives: stub)
        let p = session.presenter
        let nav = p.navigationHost
        let tablist = try XCTUnwrap(nav.adoptedTablist.flatMap { p.views[$0] })
        let appOwner = UIViewController()
        var asks = 0
        weak var retiredDrawn: DrawnTabContainer?
        var offeredStacks: [UIViewController] = []
        stub.makeContainer = { stacks in
            asks += 1
            if asks == 1 {
                p.apply(wireBatch([["op": "style", "id": Int(tablist.id),
                                    "style": ["appearance": "none", "written": ["appearance"]]]]))
                return nil
            }
            retiredDrawn = nav.tabOwner as? DrawnTabContainer
            offeredStacks = stacks
            return appOwner
        }
        stub.connect()
        waitFor("deferred offer retried against DrawnTabContainer") {
            asks == 2 && nav.tabOwner === appOwner
        }
        XCTAssertNil(nav.tabController)
        XCTAssertNotNil(appOwner.viewIfLoaded?.window)
        XCTAssertFalse(offeredStacks.isEmpty)
        XCTAssertTrue(offeredStacks.allSatisfy { $0.parent == nil || $0.parent !== retiredDrawn },
                      "accepted DrawnTabContainer handoff must detach all stacks from retired DrawnTabContainer")
        waitFor("retired DrawnTabContainer deallocated") { retiredDrawn == nil }
        stub.makeContainer = nil
    }

    func testDeclinedUITabRestorePreservesRetainedSubtitleAndUnretainedCustomActions() throws {
        guard #available(iOS 18.0, *) else { throw XCTSkip("UITab requires iOS 18") }
        let stub = TabContainerStub()
        var session: ExactSession!
        var retained0: UITab?
        weak var originalTab1: UITab?
        try autoreleasepool {
            (session, _) = try bootColdLaunch("EXACT_SEARCH_TAB_FORMS_PLAN", label: "uitab-restore-attrs", natives: stub)
            let initialTabs = try XCTUnwrap(session.presenter.navigationHost.tabController)
            XCTAssertGreaterThanOrEqual(initialTabs.tabs.count, 2)
            retained0 = initialTabs.tabs[0]
            let unretained = initialTabs.tabs[1]
            originalTab1 = unretained
            unretained.accessibilityLanguage = "fr-FR"
            unretained.accessibilityCustomActions = [UIAccessibilityCustomAction(name: "Pin") { _ in true }]
        }
        var tab1AliveInAsk: Bool?
        stub.makeContainer = { _ in
            tab1AliveInAsk = (originalTab1 != nil)
            retained0?.subtitle = "LiveSubtitle"
            return nil
        }
        stub.connect()
        XCTAssertEqual(tab1AliveInAsk, false, "unretained second UITab must deallocate before askTabContainer")
        let tabs = try XCTUnwrap(session.presenter.navigationHost.tabController)
        XCTAssertTrue(tabs.tabs[0] === retained0)
        XCTAssertEqual(tabs.tabs[0].subtitle, "LiveSubtitle", "reused retained UITab must keep live subtitle")
        XCTAssertNil(originalTab1, "unretained second UITab must have deallocated and been rebuilt")
        XCTAssertEqual(tabs.tabs[1].accessibilityLanguage, "fr-FR",
                       "rebuilt unretained UITab must preserve accessibilityLanguage")
        XCTAssertEqual(tabs.tabs[1].accessibilityCustomActions?.map(\.name), ["Pin"],
                       "rebuilt unretained UITab must preserve accessibilityCustomActions")
        withExtendedLifetime(retained0) {}
        stub.onTabs = nil
        stub.makeContainer = nil
    }

    func testUntouchedDeclinedLegacyOfferWithRouterMoveAvoidsRebuildAndStolenLog() throws {
        let stub = TabContainerStub()
        let (session, _) = try bootColdLaunch("EXACT_FIXTURE_PLAN", label: "untouched-legacy-move", natives: stub)
        let nav = session.presenter.navigationHost
        let tabs = try XCTUnwrap(nav.tabController)
        let root = try XCTUnwrap(nav.container)
        let secondTab = try XCTUnwrap(NavigationTabs.of(root, session.presenter)?.tabs.dropFirst().first)
        stub.makeContainer = { _ in
            session.presenter.press(secondTab.id)
            tabs.view.layoutIfNeeded()
            return nil
        }
        stub.connect()
        XCTAssertEqual(nav.routerTab, 1)
        XCTAssertTrue(tabs.selectedViewController === nav.tabStack(1))
        XCTAssertNotNil(tabs.selectedViewController?.view.window)
        XCTAssertEqual(try journal(session, "took the tabs' stacks"), 0,
                       "untouched declined offer must not log stolen stacks")
        XCTAssertGreaterThan(try journal(session, "navigation:"), 0, "journal helper must read live session log lines")
        stub.makeContainer = nil
    }

    func testAcceptedOfferWithReplacedTablistDeliversUpdatedTabNodeIDs() throws {
        let stub = TabContainerStub()
        let (session, _) = try bootColdLaunch("EXACT_FIXTURE_PLAN", label: "replaced-tablist-nodes", natives: stub)
        let p = session.presenter
        let nav = p.navigationHost
        let root = try XCTUnwrap(nav.container)
        let initial = try XCTUnwrap(NavigationTabs.of(root, p))
        let initialIDs = initial.tabs.map(\.id)
        let initialTablistID = initial.tablist.id
        let rebuildButton = try XCTUnwrap(p.views.values.first { $0.props["testId"] == "tabs-rebuilt" })
        let appOwner = UIViewController()
        stub.makeContainer = { _ in
            p.press(rebuildButton.id)
            return appOwner
        }
        stub.connect()
        let updated = try XCTUnwrap(NavigationTabs.of(root, p))
        let updatedIDs = updated.tabs.map(\.id)
        XCTAssertNotEqual(updated.tablist.id, initialTablistID, "pressing tabs-rebuilt must replace the tablist node")
        XCTAssertNotEqual(updatedIDs, initialIDs)
        XCTAssertTrue(nav.tabOwner === appOwner)
        XCTAssertEqual(stub.offeredTabNodes.first, initialIDs)
        XCTAssertEqual(stub.refreshedTabNodes.last, updatedIDs,
                       "accepted offer with replaced tablist must deliver updated tab node IDs")
        XCTAssertEqual(nav.adoptedTablist, updated.tablist.id)
        stub.makeContainer = nil
    }

    func testRecoverPlaceholdersPreservesAppRosterOnSeedOverrideAndDrawnContainerKeepsDisappearingOpenWhileInvisible() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "requires hosted window scene") }

        // 1. If a UITabBarController subclass replaces the roster during selection seeding,
        //    recoverPlaceholders returns without clobbering the app's new roster.
        do {
            let tbc = ReplaceOnSeedLegacyTBC()
            let vc0 = UIViewController()
            vc0.tabBarItem = UITabBarItem(title: "Zero", image: nil, tag: 0)
            let vc1 = UIViewController()
            vc1.tabBarItem = UITabBarItem(title: "One", image: nil, tag: 1)
            tbc.setViewControllers([vc0, vc1], animated: false)
            tbc.selectedIndex = 1
            tbc.loadViewIfNeeded()
            tbc.armReplaceOnSeed = true
            NavigationHost.reconcileAcceptedHandoffItems([vc0.tabBarItem!, vc1.tabBarItem!], in: tbc, stacks: [vc0, vc1])
            XCTAssertTrue(tbc.replacedDuringSeed, "second placeholder seeding call must trigger the override")
            XCTAssertEqual(tbc.viewControllers?.count, 1, "app roster installed during seeding must not be overwritten by stale expanded")
            XCTAssertTrue(tbc.viewControllers?.first === tbc.replacementRoot)
        }

        // 2. Calling select(_:) inside child.viewWillDisappear during DrawnTabContainer.viewWillDisappear
        //    must not prematurely fire child.endAppearanceTransition() or detach child.view while disappearing.
        do {
            let win = UIWindow(windowScene: scene)
            win.frame = CGRect(x: 0, y: 0, width: 390, height: 844)
            let drawn = DrawnTabContainer()
            win.rootViewController = drawn
            win.makeKeyAndVisible()
            let childA = WillDisappearSelectChild()
            let childB = UIViewController()
            drawn.setViewControllers([childA, childB], selected: 0)
            childA.onWillDisappear = { [weak drawn] in drawn?.select(1) }
            drawn.beginAppearanceTransition(false, animated: false)
            XCTAssertEqual(childA.willDisappearCount, 1)
            XCTAssertEqual(childA.didDisappearCount, 0,
                           "select(_:) during container viewWillDisappear must not close disappearingChild synchronously")
            XCTAssertTrue(childA.view.superview === drawn.view,
                          "outgoing view must stay mounted until container viewDidDisappear finishes")
            XCTAssertEqual(drawn.selectedIndex, 1)
            drawn.endAppearanceTransition()
            XCTAssertEqual(childA.didDisappearCount, 1, "container viewDidDisappear must close disappearingChild once")
            XCTAssertNil(childA.view.superview, "viewDidDisappear must remove unselected outgoing view")
            win.isHidden = true; win.rootViewController = nil
        }
    }
}

private final class ReplaceOnSeedLegacyTBC: UITabBarController {
    let account: UIViewController = {
        let vc = UIViewController()
        vc.tabBarItem = UITabBarItem(title: "Account", image: nil, tag: 99)
        return vc
    }()
    let replacementRoot: UIViewController = {
        let vc = UIViewController()
        vc.tabBarItem = UITabBarItem(title: "Replaced", image: nil, tag: 100)
        return vc
    }()
    var armReplaceOnSeed = false
    var replacedDuringSeed = false
    private var armedCallCount = 0

    override func setViewControllers(_ viewControllers: [UIViewController]?, animated: Bool) {
        var list = viewControllers ?? []
        if armReplaceOnSeed {
            armedCallCount += 1
            if armedCallCount == 2 {
                replacedDuringSeed = true
                super.setViewControllers([replacementRoot], animated: animated)
                return
            }
        }
        if !list.contains(where: { $0 === account }) { list.append(account) }
        super.setViewControllers(list, animated: animated)
    }
}

private final class WillDisappearSelectChild: UIViewController {
    var willDisappearCount = 0
    var didDisappearCount = 0
    var onWillDisappear: (() -> Void)?
    override func viewWillDisappear(_ animated: Bool) {
        super.viewWillDisappear(animated)
        willDisappearCount += 1
        let cb = onWillDisappear; onWillDisappear = nil; cb?()
    }
    override func viewDidDisappear(_ animated: Bool) {
        super.viewDidDisappear(animated)
        didDisappearCount += 1
    }
}

private final class WillMoveReacceptContainer: UIViewController {
    private let onDetach: () -> Void
    init(_ onDetach: @escaping () -> Void) {
        self.onDetach = onDetach
        super.init(nibName: nil, bundle: nil)
    }
    required init?(coder: NSCoder) { nil }
    override func willMove(toParent parent: UIViewController?) {
        super.willMove(toParent: parent)
        if parent == nil { onDetach() }
    }
}

private final class CachedTabBar: UITabBar {
    var displayedItems: [UITabBarItem] = []
    override var items: [UITabBarItem]? {
        didSet { if let items { displayedItems = items } }
    }
}

private final class RemovingBarOnLeaveContainer: UIViewController {
    var bar: UITabBar? = UITabBar(frame: CGRect(x: 0, y: 0, width: 390, height: 58))
    private let leaveView = HandoffWindowLeaveProbe()
    func install(_ item: UITabBarItem) {
        loadViewIfNeeded()
        if let bar {
            bar.items = [item]
            view.addSubview(bar)
            bar.layoutIfNeeded()
        }
        leaveView.onLeave = { [weak self] in
            self?.bar?.removeFromSuperview()
            self?.bar = nil
        }
        view.addSubview(leaveView)
    }
}

private final class HandoffWindowLeaveProbe: UIView {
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
