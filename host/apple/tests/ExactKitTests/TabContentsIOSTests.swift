#if os(iOS)
import UIKit
import XCTest
@testable import ExactKit
@testable import ExactNavigation
@testable import ExactNativeViews

/// LLP 1075.003 §3.6: a tab container the app owns sends Exact its intents
/// (`ExactTabContents.back`, `open`), which Exact applies as the platform and
/// the router do. Over the native fixture's segmented container
/// (`EXACT_FIXTURE_CONTAINER=app`), whose `goBack` and `open(_:)` send them.
final class TabContentsIOSTests: XCTestCase {
    private var window: UIWindow?
    private var sessions: [ExactSession] = []
    private var animationsWereEnabled = true

    override func setUp() {
        super.setUp()
        animationsWereEnabled = UIView.areAnimationsEnabled
        UIView.setAnimationsEnabled(false)
        setenv("EXACT_FIXTURE_CONTAINER", "app", 1)
    }

    override func tearDown() {
        for session in sessions { session.destroy() }
        sessions = []
        window?.isHidden = true
        window = nil
        unsetenv("EXACT_FIXTURE_CONTAINER")
        NativeViews.uninstallTable()
        UIView.setAnimationsEnabled(animationsWereEnabled)
        super.tearDown()
    }

    /// The container's Back goes back from the selected route as the
    /// platform's Back does, and the stack follows the router; at the stack's
    /// root there is nothing to go back to, and Exact says so when the
    /// queued Back runs.
    func testTheAppsContainerGoesBackAsThePlatformsBackDoes() throws {
        let session = try fixture("contents-back")
        let navigation = session.presenter.navigationHost
        let owner = try XCTUnwrap(navigation.tabOwner)
        let home = try XCTUnwrap(navigation.tabStack(0) as? UINavigationController)
        try pushDetail(session, home)
        goBack(owner)
        waitFor("the stack followed the router back") {
            home.viewControllers.count == 1 && !navigation.inTransition && !session.presenter.views.values.contains { $0.props["testId"] == "route-detail" }
        }
        XCTAssertEqual(journal(session, "tabs: back() refused"), 0)
        goBack(owner)
        waitFor("refused as it runs: nothing to go back to at the root") { self.journal(session, "tabs: back() refused") == 1 }
        XCTAssertEqual(home.viewControllers.count, 1)
    }

    /// The container's Back is the Back of the stack in front: under a sheet
    /// whose own stack shows its root, nothing is beneath it, so the Back is
    /// refused and the sheet stays.
    func testTheAppsContainersBackIsRefusedUnderASheet() throws {
        guard hostedWindowScene() != nil else { throw missing("scene", "a presentation completes only in a scene's window") }
        let session = try fixture("contents-back-sheet")
        let navigation = session.presenter.navigationHost
        let owner = try XCTUnwrap(navigation.tabOwner)
        try tapNode(session, "detail")
        waitFor("Detail is pushed") { navigation.navigation?.viewControllers.count == 2 && !navigation.inTransition }
        // Pressed as its handler is: the button is Home's, under Detail
        session.presenter.press(try XCTUnwrap(session.presenter.views.values.first { $0.props["testId"] == "open-note" }).id)
        waitFor("Note is presented") {
            !navigation.presentedNavigations.isEmpty && !navigation.inTransition && !session.presenter.modalHost.inTransition
        }
        let home = try XCTUnwrap(navigation.tabStack(0) as? UINavigationController)
        goBack(owner)
        waitFor("refused as it runs: nothing beneath the sheet's root") {
            self.journal(session, nothingBeneath) == 1
        }
        XCTAssertFalse(navigation.presentedNavigations.isEmpty, "the sheet stays")
        XCTAssertEqual(home.viewControllers.count, 2, "and Detail under it")
    }

    /// The container opens a URL as one that arrived from the system: the
    /// router goes there, and the container shows the tab it chose; empty
    /// text is not taken, and the container's refusal is journaled.
    func testTheAppsContainerOpensAURLAsOneThatArrived() throws {
        let session = try fixture("contents-open")
        let navigation = session.presenter.navigationHost
        let owner = try XCTUnwrap(navigation.tabOwner)
        let second = try XCTUnwrap(navigation.tabStack(1))
        let control = try segmentedControl(owner)
        owner.perform(Selector(("open:")), with: "/second")
        XCTAssertEqual(owner.value(forKey: "intentTaken") as? Bool, true, "queued")
        waitFor("the router chose the second tab, which the container shows") {
            navigation.primaryNavigation === second && !navigation.inTransition && control.selectedSegmentIndex == 1
        }
        XCTAssertEqual(journal(session, "tabs: open(/second) refused"), 0)
        owner.perform(Selector(("open:")), with: "")
        XCTAssertEqual(owner.value(forKey: "intentTaken") as? Bool, false, "empty text")
        XCTAssertEqual(journal(session, "tabs: open() refused"), 1)
    }

    /// A URL over 64 KB is refused at the asking and not queued. The
    /// refusals name it without its query and fragment, where tokens usually
    /// travel; a path of 64 KB as it is, and a longer one by the whole URL's
    /// length.
    func testTheAppsContainerRefusesAURLOver64KBAndJournalsItWithoutItsQuery() throws {
        let session = try fixture("contents-open-long")
        let owner = try XCTUnwrap(session.presenter.navigationHost.tabOwner)
        let url = "/second?token=" + String(repeating: "a", count: hatchTextBytes) + "#part"
        owner.perform(Selector(("open:")), with: url)
        XCTAssertEqual(owner.value(forKey: "intentTaken") as? Bool, false, "over 64 KB")
        XCTAssertEqual(session.presenter.elements.inFlight, 0, "not queued")
        XCTAssertEqual(journal(session, "hatch tabs: open(/second) refused: \(url.utf8.count) bytes is over 64 KB"), 1, "Exact says why")
        XCTAssertEqual(journal(session, "open(/second) refused"), 2, "and the container's call is refused, by the same name")
        XCTAssertEqual(journal(session, "token="), 0)
        XCTAssertEqual(journal(session, "#part"), 0)
        let path = "/" + String(repeating: "b", count: hatchTextBytes) + "?key=k"
        owner.perform(Selector(("open:")), with: path)
        XCTAssertEqual(owner.value(forKey: "intentTaken") as? Bool, false, "over 64 KB")
        XCTAssertEqual(journal(session, "hatch tabs: open(\(path.utf8.count) bytes) refused: \(path.utf8.count) bytes is over 64 KB"), 1, "Exact names it by its length")
        XCTAssertEqual(journal(session, "open(\(path.utf8.count) bytes) refused"), 2, "and so does the container")
        XCTAssertEqual(journal(session, "bbbbbbbbbbbbbbbb"), 0)
        XCTAssertEqual(journal(session, "key="), 0)
        // A path of exactly 64 KB is named as it is on both sides, which holds the module's copy of the bound to the host's
        let edge = "/" + String(repeating: "d", count: hatchTextBytes - 1)
        owner.perform(Selector(("open:")), with: edge + "?key=k")
        XCTAssertEqual(owner.value(forKey: "intentTaken") as? Bool, false, "over 64 KB")
        XCTAssertEqual(journal(session, "tabs: open(\(edge)) refused"), 2, "both refusals name the path")
    }

    /// A URL of 64 KB is taken. With the act queue full, a URL is refused,
    /// and the queue names it without its query and fragment, and by its `?`
    /// or `#` when it begins with one.
    func testTheAppsContainerTakesA64KBURLAndAFullQueueRefusesOneWithoutItsQuery() throws {
        let session = try fixture("contents-open-full")
        let owner = try XCTUnwrap(session.presenter.navigationHost.tabOwner)
        let elements = session.presenter.elements
        let bound = "/second?" + String(repeating: "c", count: hatchTextBytes - 8)
        XCTAssertEqual(bound.utf8.count, hatchTextBytes)
        owner.perform(Selector(("open:")), with: bound)
        XCTAssertEqual(owner.value(forKey: "intentTaken") as? Bool, true, "64 KB is within the bound")
        for _ in elements.inFlight..<ElementHatches.maxQueued { owner.perform(Selector(("open:")), with: "/second") }
        XCTAssertEqual(elements.inFlight, ElementHatches.maxQueued)
        owner.perform(Selector(("open:")), with: "/second?token=t#part")
        XCTAssertEqual(owner.value(forKey: "intentTaken") as? Bool, false, "the queue is full")
        XCTAssertEqual(journal(session, "hatch tabs: open(/second) refused: the act queue is full"), 1)
        owner.perform(Selector(("open:")), with: "?token=t#part")
        XCTAssertEqual(owner.value(forKey: "intentTaken") as? Bool, false, "the queue is full")
        XCTAssertEqual(journal(session, "hatch tabs: open(?) refused: the act queue is full"), 1, "named by its `?`, not as an empty URL")
        XCTAssertEqual(journal(session, "tabs: open(?) refused"), 2, "and so is the container's call")
        owner.perform(Selector(("open:")), with: "#part")
        XCTAssertEqual(journal(session, "tabs: open(#) refused"), 2, "one that begins with its fragment by its `#`")
        XCTAssertEqual(journal(session, "token="), 0)
        XCTAssertEqual(journal(session, "#part"), 0)
    }

    /// An intent sent from inside the container's `onSelect`, which Exact
    /// calls while it applies the router's choice, moves nothing inside the
    /// callback, and the router and the container end at the tab it opens.
    func testAnIntentSentFromInsideOnSelectLeavesTheRouterAndTheContainerAgreeing() throws {
        let session = try fixture("contents-reentry")
        let navigation = session.presenter.navigationHost
        let owner = try XCTUnwrap(navigation.tabOwner)
        let home = try XCTUnwrap(navigation.tabStack(0))
        let control = try segmentedControl(owner)
        owner.setValue("/", forKey: "openOnNextSelect")
        owner.perform(Selector(("open:")), with: "/second")
        waitFor("the router and the container at Home again") {
            navigation.routerTab == 0 && navigation.primaryNavigation === home && control.selectedSegmentIndex == 0
                && !navigation.inTransition && owner.value(forKey: "openOnNextSelect") == nil
        }
        XCTAssertEqual(owner.value(forKey: "selectedJustAfterOpen") as? Int, 1, "nothing moved inside onSelect")
        XCTAssertEqual(journal(session, "refused"), 0)
    }

    /// A Back the container sends from inside its `onSelect`, which Exact
    /// calls while it applies the router's choice of another tab, is the Back
    /// of the tab chosen: it runs once that choice is applied, so the tab
    /// left keeps its stack, and the chosen tab's root has nothing beneath.
    func testABackSentFromInsideOnSelectIsTheChosenTabsBack() throws {
        let session = try fixture("contents-back-reentry")
        let navigation = session.presenter.navigationHost
        let owner = try XCTUnwrap(navigation.tabOwner)
        let home = try XCTUnwrap(navigation.tabStack(0) as? UINavigationController)
        let second = try XCTUnwrap(navigation.tabStack(1))
        let control = try segmentedControl(owner)
        try pushDetail(session, home)
        owner.setValue(true, forKey: "backOnNextSelect")
        // The control's action, as a tap sends it: a bare test run has no application to send it through
        control.selectedSegmentIndex = 1
        owner.perform(Selector(("chose")))
        waitFor("refused as it runs: the second tab's root has nothing beneath") {
            self.journal(session, nothingBeneath) == 1
        }
        XCTAssertTrue(navigation.primaryNavigation === second, "the second tab in front")
        XCTAssertEqual(home.viewControllers.count, 2, "Home keeps Detail")
    }

    /// Intents queued before their container's term ended do not run in a
    /// later term, though a successor holds the tabs when they come to run:
    /// the containers after the sender did not send them.
    func testAnIntentQueuedBeforeItsContainerRetiredIsRefused() throws {
        let session = try fixture("contents-retired")
        let navigation = session.presenter.navigationHost
        let owner = try XCTUnwrap(navigation.tabOwner)
        let home = try XCTUnwrap(navigation.tabStack(0) as? UINavigationController)
        try pushDetail(session, home)
        goBack(owner)
        let control = try segmentedControl(owner)
        control.selectedSegmentIndex = 1
        owner.perform(Selector(("chose")))
        owner.perform(Selector(("open:")), with: "/second")
        let refused = "hatch tabs: an intent refused: the container that sent it retired"
        XCTAssertEqual(journal(session, refused), 0, "nothing ran within the turn")
        XCTAssertEqual(navigation.routerTab, 0, "the router is at Home still")
        XCTAssertEqual(home.viewControllers.count, 2, "with Detail")
        // The tabs' containers built again, as a change to the tabs builds them (`reshape`)
        navigation.retireTabs()
        navigation.sync(Batch(ops: [], timers: false, motion: false, clock: nil, error: nil))
        let successor = try XCTUnwrap(navigation.tabOwner, "a successor holds the tabs")
        XCTAssertFalse(successor === owner)
        waitFor("all refused as they run") { self.journal(session, refused) == 3 }
        XCTAssertTrue(navigation.tabOwner === successor)
        // Retiring the tabs empties the old stacks; the successor's Home stack holds the routes the router keeps
        XCTAssertEqual((navigation.tabStack(0) as? UINavigationController)?.viewControllers.count, 2, "Home keeps Detail")
    }

    /// An intent queued before its container left the tabs is refused, though
    /// the same container holds them again when it runs, as an app that keeps
    /// its container returns it from `tabContainer` once more.
    func testAnIntentQueuedBeforeItsContainerTookTheTabsAgainIsRefused() throws {
        let session = try fixture("contents-readopted")
        let navigation = session.presenter.navigationHost
        let owner = try XCTUnwrap(navigation.tabOwner)
        goBack(owner)
        // The container leaves the tabs and takes them again within the turn, as retiring and adopting it set them
        navigation.tabOwner = nil
        navigation.tabOwner = owner
        waitFor("refused as it runs") { self.journal(session, "hatch tabs: an intent refused: the container that sent it retired") == 1 }
        XCTAssertEqual(journal(session, nothingBeneath), 0, "the Back did not run at the root")
        XCTAssertTrue(navigation.tabOwner === owner)
    }

    func testColdLaunchLazySplitContainerDetachesStacksDeallocatesBeforeMountAndKeepsRetainedItemSafe() throws {
        for key in ["EXACT_FIXTURE_PLAN", "EXACT_SEARCH_TAB_FORMS_PLAN"] {
            let stub = TabContainerStub()
            var retired: WeakBox<UITabBarController>?
            var retiredDetachedInViewDidLoad = false
            var observedParents: [UIViewController?] = []
            var observedTabOwners: [UITabBarController?] = []
            var retainedItem0: UITabBarItem?
            stub.makeContainer = { controllers in
                retainedItem0 = controllers.first?.tabBarItem
                return LazySplitTabContainer(controllers) { parents, tabOwners in
                    observedParents = parents
                    observedTabOwners = tabOwners
                    let old = retired?.value
                    retiredDetachedInViewDidLoad = old == nil
                        || (old?.parent == nil && old?.viewIfLoaded?.superview == nil && old?.viewControllers?.isEmpty != false)
                }
            }
            let (session, retiredBox) = try coldLaunchFixture(key, natives: stub) { retired = $0 }
            let nav = session.presenter.navigationHost
            let stacks = nav.tabPanels.compactMap { nav.tabStacks[$0] }
            XCTAssertGreaterThanOrEqual(stacks.count, 2, "\(key): fixture has at least two tabs")
            XCTAssertEqual(observedParents.count, stacks.count, "\(key): viewDidLoad ran on mount")
            XCTAssertTrue(observedParents.allSatisfy { $0 == nil }, "\(key): stacks detached before mount")
            XCTAssertTrue(observedTabOwners.allSatisfy { $0 == nil }, "\(key): stacks detached from UITab before mount")
            XCTAssertTrue(retiredDetachedInViewDidLoad, "\(key): retired TabController detached before viewDidLoad")
            XCTAssertNil(retiredBox.value, "\(key): retired TabController deallocated before replayTabs returned")
            let owner = try XCTUnwrap(nav.tabOwner as? LazySplitTabContainer)
            XCTAssertTrue(owner.split.viewController(for: .primary) === stacks[0], "\(key): split primary mounted")
            XCTAssertTrue(owner.split.viewController(for: .secondary) === stacks[1], "\(key): split secondary mounted")
            for unmounted in stacks.dropFirst(2) {
                XCTAssertNil(unmounted.parent, "\(key): unmounted lazy stack has no foreign parent")
            }
            let item = try XCTUnwrap(retainedItem0)
            XCTAssertTrue(stacks[0].tabBarItem === item, "\(key): unadopted stack kept its UITabBarItem identity")
            item.title = "MutatedRetained"
            stacks[0].title = "MutatedStack"
            XCTAssertEqual(item.title, "MutatedStack", "\(key): mutating retained UITabBarItem after retirement succeeds")
            session.destroy()
            sessions.removeAll { $0 === session }
            // Mutating retained item even after retireTabs()/session.destroy() must remain crash-free.
            item.title = "MutatedAfterDestroy"
            XCTAssertEqual(item.title, "MutatedAfterDestroy")
        }
    }

    func testColdLaunchLazyUITabsContainerAdoptsStacksAfterRetirement() throws {
        guard #available(iOS 18.0, *) else { throw XCTSkip("UITab requires iOS 18") }
        for key in ["EXACT_FIXTURE_PLAN", "EXACT_SEARCH_TAB_FORMS_PLAN"] {
            let stub = TabContainerStub()
            var observedParents: [UIViewController?] = []
            var observedTabs: [UITab?] = []
            stub.makeContainer = { controllers in
                LazyUITabsContainer(controllers) { parents, tabs in
                    observedParents = parents
                    observedTabs = tabs
                }
            }
            let (session, retiredBox) = try coldLaunchFixture(key, natives: stub)
            let nav = session.presenter.navigationHost
            let owner = try XCTUnwrap(nav.tabOwner as? LazyUITabsContainer)
            let stacks = nav.tabPanels.compactMap { nav.tabStacks[$0] }
            XCTAssertEqual(observedParents.count, stacks.count, "\(key): viewDidLoad ran on mount")
            XCTAssertTrue(observedParents.allSatisfy { $0 == nil }, "\(key): stacks detached before UITab mount")
            XCTAssertTrue(observedTabs.allSatisfy { $0 == nil }, "\(key): stacks cleared from Exact UITab before mount")
            XCTAssertNil(retiredBox.value)
            XCTAssertEqual(owner.tabs.tabs.count, stacks.count, "\(key): app UITabBarController owns every UITab")
            XCTAssertTrue(stacks[0].parent === owner.tabs, "\(key): selected stack mounts cleanly into app UITab")
            XCTAssertTrue(stacks[0].tab?.tabBarController === owner.tabs, "\(key): selected stack UITab belongs to app container")
            session.destroy()
            sessions.removeAll { $0 === session }
        }
    }

    func testColdLaunchPartialSyncContainerPreservesAdoptedStackAndCustomTabBarItem() throws {
        for key in ["EXACT_FIXTURE_PLAN", "EXACT_SEARCH_TAB_FORMS_PLAN"] {
            let stub = TabContainerStub()
            var parentsInViewDidLoad: [UIViewController?] = []
            var customItem: UITabBarItem?
            var displacedOriginalItem: UITabBarItem?
            stub.makeContainer = { controllers in
                if let first = controllers.first {
                    displacedOriginalItem = first.tabBarItem
                    let item = UITabBarItem(title: "Custom", image: nil, tag: 7)
                    item.titlePositionAdjustment = UIOffset(horizontal: 0, vertical: 6)
                    first.tabBarItem = item
                    customItem = item
                }
                return PartialSyncTabContainer(controllers) { parents in
                    parentsInViewDidLoad = parents
                }
            }
            let (session, retiredBox) = try coldLaunchFixture(key, natives: stub)
            let nav = session.presenter.navigationHost
            let owner = try XCTUnwrap(nav.tabOwner as? PartialSyncTabContainer)
            let stacks = nav.tabPanels.compactMap { nav.tabStacks[$0] }
            XCTAssertTrue((parentsInViewDidLoad.first ?? nil) === owner, "\(key): synchronously adopted stack stays parented")
            XCTAssertTrue(parentsInViewDidLoad.dropFirst().allSatisfy { $0 == nil }, "\(key): remaining stacks detached before viewDidLoad")
            XCTAssertNil(retiredBox.value)
            XCTAssertTrue(stacks.allSatisfy { $0.parent === owner }, "\(key): all stacks belong to app container")
            XCTAssertTrue(stacks[0].tabBarItem === customItem, "\(key): app-assigned UITabBarItem identity preserved")
            XCTAssertEqual(stacks[0].tabBarItem.titlePositionAdjustment.vertical, 6, "\(key): app-assigned UITabBarItem adjustment preserved")
            stacks[0].title = "Updated"
            stacks[0].tabBarItem.badgeValue = "1"
            XCTAssertEqual(stacks[0].tabBarItem.badgeValue, "1")
            // Mutating the displaced original item after retirement and after retireTabs() must not trap.
            let original = try XCTUnwrap(displacedOriginalItem)
            original.title = "DisplacedAfterHandoff"
            XCTAssertEqual(original.title, "DisplacedAfterHandoff")
            session.destroy()
            sessions.removeAll { $0 === session }
            original.title = "DisplacedAfterDestroy"
            stacks[0].title = "StackAfterDestroy"
            XCTAssertEqual(original.title, "DisplacedAfterDestroy")
            XCTAssertEqual(stacks[0].tabBarItem.title, "StackAfterDestroy")
        }
    }

    func testColdLaunchFullSyncTabBarControllerKeepsAdoptedStacksIntact() throws {
        for key in ["EXACT_FIXTURE_PLAN", "EXACT_SEARCH_TAB_FORMS_PLAN"] {
            let stub = TabContainerStub()
            stub.makeContainer = { controllers in
                let bar = UITabBarController()
                bar.setViewControllers(controllers, animated: false)
                bar.loadViewIfNeeded()
                return bar
            }
            let (session, retiredBox) = try coldLaunchFixture(key, natives: stub)
            let nav = session.presenter.navigationHost
            let owner = try XCTUnwrap(nav.tabOwner as? UITabBarController)
            let stacks = nav.tabPanels.compactMap { nav.tabStacks[$0] }
            XCTAssertEqual(owner.viewControllers?.count, stacks.count)
            XCTAssertTrue(stacks.allSatisfy { $0.parent === owner })
            XCTAssertTrue(stacks[0].view.isDescendant(of: owner.view))
            XCTAssertNil(retiredBox.value)
            stacks[0].tabBarItem.title = "RenamedSync"
            stacks[0].tabBarItem.badgeValue = "2"
            owner.view.layoutIfNeeded()
            let labels = renderedLabels(in: owner.tabBar)
            XCTAssertTrue(labels.contains("RenamedSync"), "\(key): app tabBar renders updated title (\(labels))")
            XCTAssertTrue(labels.contains("2"), "\(key): app tabBar renders updated badge (\(labels))")
            session.destroy()
            sessions.removeAll { $0 === session }
        }

        // Synchronous iOS 18+ UITab adoption inside tabContainer works on UITab-backed cold launch without sharing exception.
        if #available(iOS 18.0, *) {
            let stub = TabContainerStub()
            stub.makeContainer = { controllers in
                let bar = UITabBarController()
                let made = controllers.enumerated().map { index, stack in
                    UITab(title: "SyncTab \(index)", image: nil, identifier: "sync-tab-\(index)") { _ in stack }
                }
                bar.setTabs(made, animated: false)
                if let first = made.first { bar.selectedTab = first }
                return bar
            }
            let (session, retiredBox) = try coldLaunchFixture("EXACT_SEARCH_TAB_FORMS_PLAN", natives: stub)
            let nav = session.presenter.navigationHost
            let owner = try XCTUnwrap(nav.tabOwner as? UITabBarController)
            let stacks = nav.tabPanels.compactMap { nav.tabStacks[$0] }
            XCTAssertNil(retiredBox.value)
            XCTAssertEqual(owner.tabs.count, stacks.count)
            XCTAssertTrue(stacks[0].parent === owner)
            stacks[0].tabBarItem.title = "SyncUITabRenamed"
            stacks[0].tabBarItem.badgeValue = "5"
            owner.view.layoutIfNeeded()
            let labels = renderedLabels(in: owner.tabBar)
            XCTAssertTrue(labels.contains("SyncUITabRenamed"), "sync UITab bar renders title (\(labels))")
            XCTAssertTrue(labels.contains("5"), "sync UITab bar renders badge (\(labels))")
            session.destroy()
            sessions.removeAll { $0 === session }
        }
    }

    func testColdLaunchDeclinedTabContainerPreservesTabsAndRemountsStolenSelection() throws {
        for key in ["EXACT_FIXTURE_PLAN", "EXACT_SEARCH_TAB_FORMS_PLAN"] {
            for mode in ["untouched", "stolen-child", "detached-only"] {
                let stub = TabContainerStub()
                stub.onTabs = { controller, event in
                    guard event == 0, let bar = controller as? UITabBarController else { return }
                    bar.tabBar.barTintColor = .systemPurple
                    if #available(iOS 18.0, *), let first = bar.tabs.first {
                        first.badgeValue = "9"
                    }
                }
                let temporaryHost = UIViewController()
                stub.makeContainer = { controllers in
                    if mode == "stolen-child", let selected = controllers.first {
                        temporaryHost.addChild(selected)
                        selected.view.frame = temporaryHost.view.bounds
                        temporaryHost.view.addSubview(selected.view)
                        selected.didMove(toParent: temporaryHost)
                    } else if mode == "detached-only", let selected = controllers.first {
                        selected.willMove(toParent: nil)
                        selected.viewIfLoaded?.removeFromSuperview()
                        selected.removeFromParent()
                    }
                    return nil
                }
                let (session, originalFirstTabID) = try coldLaunchDeclinedFixture(key, natives: stub)
                let nav = session.presenter.navigationHost
                let kept = try XCTUnwrap(nav.tabController, "\(key)/\(mode): declined handoff keeps Exact TabController")
                let stacks = nav.tabPanels.compactMap { nav.tabStacks[$0] }
                if mode == "untouched" {
                    XCTAssertEqual(journal(session, "hatch: tabContainer took the tabs' stacks"), 0,
                                   "\(key)/untouched: must not log stolen-stack recovery")
                }
                XCTAssertEqual(kept.tabBar.barTintColor, .systemPurple, "\(key)/\(mode): tabs hatch barTintColor survives")
                XCTAssertNotNil(kept.tabBar.selectedItem, "\(key)/\(mode): visible tabBar.selectedItem preserved")
                XCTAssertEqual(kept.tabBar.selectedItem, kept.tabBar.items?[kept.selectedIndex], "\(key)/\(mode): selectedItem matches selectedIndex")
                XCTAssertTrue(stacks[0].parent === kept, "\(key)/\(mode): selected stack parent restored")
                XCTAssertTrue(stacks[0].view.isDescendant(of: kept.view), "\(key)/\(mode): selected stack view mounted in kept container")
                if #available(iOS 18.0, *), !kept.tabs.isEmpty {
                    XCTAssertEqual(kept.tabs.first?.identifier, originalFirstTabID, "\(key)/\(mode): UITab identifier preserved")
                    XCTAssertEqual(kept.tabs.first?.badgeValue, "9", "\(key)/\(mode): UITab badgeValue preserved")
                } else {
                    XCTAssertEqual(kept.viewControllers?.count, stacks.count, "\(key)/\(mode): viewControllers count preserved")
                }
                session.destroy()
                sessions.removeAll { $0 === session }
            }
        }
    }

    func testColdLaunchDeclinedTabContainerWithMoreTabLeavesMoreIntact() throws {
        let stub = TabContainerStub()
        stub.makeContainer = { _ in nil }
        let (session, _) = try coldLaunchDeclinedFixture("EXACT_MORE_TABS_PLAN", natives: stub) { session in
            let nav = session.presenter.navigationHost
            let sixth = try XCTUnwrap(nav.tabPanels.last.flatMap { nav.tabStacks[$0] })
            try self.tapNode(session, "tab-six")
            self.waitFor("sixth tab selected under More") {
                nav.more != nil && sixth.parent === nav.more
            }
        }
        let nav = session.presenter.navigationHost
        let sixth = try XCTUnwrap(nav.tabPanels.last.flatMap { nav.tabStacks[$0] })
        XCTAssertNotNil(nav.tabController)
        XCTAssertTrue(sixth.parent === nav.more, "PlainTab shown under More remains parented to More after declined handoff")
        XCTAssertEqual(journal(session, "hatch: tabContainer took the tabs' stacks but returned no container"), 0,
                       "declined handoff must not treat a tab shown under More as stolen")
        session.destroy()
        sessions.removeAll { $0 === session }
    }

    func testColdLaunchReentrantTabsHatchRetirementAbortsHandoff() throws {
        let stub = TabContainerStub()
        var endedEvents = 0
        weak var weakSession: ExactSession?
        stub.onTabs = { _, event in
            if event == 1 {
                weakSession?.presenter.navigationHost.retireTabs()
            } else if event == 3 {
                endedEvents += 1
            }
        }
        var abortedContainer: UIViewController?
        stub.makeContainer = { _ in
            guard abortedContainer == nil else { return nil }
            let vc = UIViewController()
            abortedContainer = vc
            return vc
        }
        let (session, _) = try coldLaunchDeclinedFixture("EXACT_FIXTURE_PLAN", natives: stub, waitForDecline: false) { session in
            weakSession = session
        }
        waitFor("reentrant retirement aborted handoff") { endedEvents == 1 }
        let nav = session.presenter.navigationHost
        let aborted = try XCTUnwrap(abortedContainer)
        XCTAssertTrue(nav.tabOwner !== aborted, "reentrant retirement must not install aborted container as tabOwner")
        XCTAssertNil(aborted.parent, "aborted container must not be mounted")
        session.destroy()
        sessions.removeAll { $0 === session }
    }

    func testColdLaunchSyncAdoptKeepsRetainedCustomBarAndTabsHatchItemsSafe() throws {
        // 1. Retained tabBarItem mutated after synchronous adoption, deallocation, and retireTabs() on UITab path.
        let stub1 = TabContainerStub()
        var retained: UITabBarItem?
        stub1.makeContainer = { stacks in
            retained = stacks[0].tabBarItem
            return PartialSyncTabContainer(stacks) { _ in }
        }
        let (s1, retired1) = try coldLaunchFixture("EXACT_SEARCH_TAB_FORMS_PLAN", natives: stub1)
        XCTAssertNil(retired1.value)
        let item1 = try XCTUnwrap(retained)
        let stack1 = try XCTUnwrap(s1.presenter.navigationHost.tabStack(0))
        XCTAssertTrue(stack1.tabBarItem === item1, "stack keeps exact tabBarItem identity")
        item1.title = "app-mutation"
        item1.badgeValue = "9"
        XCTAssertEqual(item1.title, "app-mutation")
        XCTAssertEqual(item1.badgeValue, "9")
        s1.destroy()
        sessions.removeAll { $0 === s1 }
        // Mutating retained item AND stack.title after retireTabs()/destroy must remain crash-free.
        item1.title = "after-retire"
        stack1.title = "stack-after-retire"
        XCTAssertEqual(item1.title, "stack-after-retire")

        // 2. Unloaded app custom UITabBar preserves item identity and renders title + badge updates in its UILabels.
        let stub2 = TabContainerStub()
        var initial2: UITabBarItem?
        stub2.makeContainer = { stacks in
            initial2 = stacks[0].tabBarItem
            let owner = UnloadedCustomBarContainer(stacks)
            XCTAssertNil(owner.viewIfLoaded)
            return owner
        }
        let (s2, retired2) = try coldLaunchFixture("EXACT_SEARCH_TAB_FORMS_PLAN", natives: stub2)
        XCTAssertNil(retired2.value)
        let owner2 = try XCTUnwrap(s2.presenter.navigationHost.tabOwner as? UnloadedCustomBarContainer)
        let first2 = try XCTUnwrap(s2.presenter.navigationHost.tabStack(0))
        XCTAssertTrue(owner2.bar.items?.first === initial2)
        XCTAssertTrue(first2.tabBarItem === owner2.bar.items?.first, "custom UITabBar and stack keep same item identity")
        first2.tabBarItem.title = "RenamedCustomBar"
        first2.tabBarItem.badgeValue = "42"
        owner2.bar.layoutIfNeeded()
        let barLabels = renderedLabels(in: owner2.bar)
        XCTAssertTrue(barLabels.contains("RenamedCustomBar"), "custom UITabBar must render updated title (\(barLabels))")
        XCTAssertTrue(barLabels.contains("42"), "custom UITabBar must render updated badge (\(barLabels))")
        s2.destroy()
        sessions.removeAll { $0 === s2 }

        // 3. Custom UITabBarItem installed by tabsHatch(event: 0) keeps identity and stays safe past retireTabs().
        let stub3 = TabContainerStub()
        let customized = UITabBarItem(title: "my item", image: nil, tag: 3)
        stub3.onTabs = { vc, event in
            if event == 0 { (vc as? UITabBarController)?.selectedViewController?.tabBarItem = customized }
        }
        stub3.makeContainer = { stacks in
            XCTAssertTrue(stacks[0].tabBarItem === customized)
            return PartialSyncTabContainer(stacks) { _ in }
        }
        let (s3, retired3) = try coldLaunchFixture("EXACT_SEARCH_TAB_FORMS_PLAN", natives: stub3)
        XCTAssertNil(retired3.value)
        XCTAssertTrue(s3.presenter.navigationHost.tabStack(0)?.tabBarItem === customized, "tabs hatch custom item must keep identity")
        customized.title = "updated"
        XCTAssertEqual(customized.title, "updated")
        s3.destroy()
        sessions.removeAll { $0 === s3 }
        customized.title = "updated-after-destroy"
        XCTAssertEqual(customized.title, "updated-after-destroy")
    }

    func testColdLaunchReentrantSyncUnmountAndReplacementPreserveOwnershipInvariants() throws {
        // 1. Nested sync inside tabsHatch(event: 0) still deallocates retiring controller before replayTabs returns.
        let stub1 = TabContainerStub()
        var session1: ExactSession!
        let old1: WeakBox<UITabBarController> = try autoreleasepool {
            let (s, _) = try bootColdLaunchSession("EXACT_FIXTURE_PLAN", label: "reentrant-e0", natives: stub1)
            session1 = s
            return WeakBox(s.presenter.navigationHost.tabController)
        }
        let nav1 = session1.presenter.navigationHost
        stub1.makeContainer = { stacks in LazySplitTabContainer(stacks) { _, _ in } }
        stub1.onTabs = { _, event in
            if event == 0 { nav1.sync(Batch(ops: [], timers: false, motion: false, clock: nil, error: nil)) }
        }
        stub1.connect()
        XCTAssertNil(old1.value, "nested sync from event 0 must still deallocate retiring controller")
        XCTAssertNotNil(nav1.tabOwner as? LazySplitTabContainer)
        stub1.onTabs = nil
        session1.destroy()
        sessions.removeAll { $0 === session1 }

        // 2. Nested sync inside tabsHatch(event: 1) never re-announces built ([0, 1], not [0, 1, 0]).
        let stub2 = TabContainerStub()
        let (session2, _) = try bootColdLaunchSession("EXACT_FIXTURE_PLAN", label: "reentrant-e1-sync", natives: stub2)
        let nav2 = session2.presenter.navigationHost
        var events2: [UInt32] = []
        stub2.makeContainer = { stacks in LazySplitTabContainer(stacks) { _, _ in } }
        stub2.onTabs = { _, event in
            events2.append(event)
            if event == 1 { nav2.sync(Batch(ops: [], timers: false, motion: false, clock: nil, error: nil)) }
        }
        stub2.connect()
        XCTAssertEqual(events2, [0, 1], "nested sync in event 1 must not re-announce retiring controller as built")
        stub2.onTabs = nil
        session2.destroy()
        sessions.removeAll { $0 === session2 }

        // 3. Reentrant retireTabs + sync installing successor in event 1 must not fire stale event 3 after successor installs.
        let stub3 = TabContainerStub()
        let (session3, _) = try bootColdLaunchSession("EXACT_FIXTURE_PLAN", label: "reentrant-successor", natives: stub3)
        let nav3 = session3.presenter.navigationHost
        let first3 = UIViewController()
        let next3 = UIViewController()
        var asked3 = 0
        var endedNext3 = false
        stub3.makeContainer = { _ in
            asked3 += 1
            return asked3 == 1 ? first3 : next3
        }
        stub3.onTabs = { _, event in
            if event == 1 {
                nav3.retireTabs()
                nav3.sync(Batch(ops: [], timers: false, motion: false, clock: nil, error: nil))
            } else if event == 3, nav3.tabOwner === next3 {
                endedNext3 = true
            }
        }
        stub3.connect()
        XCTAssertTrue(nav3.tabOwner === next3)
        XCTAssertNotNil(next3.viewIfLoaded?.window)
        XCTAssertFalse(endedNext3, "aborted handoff must not send event 3 after successor installed")
        stub3.onTabs = nil
        session3.destroy()
        sessions.removeAll { $0 === session3 }

        // 4. Reentrant retireTabs during container unmount (didMoveToWindow) must not mount retired owner.
        let stub4 = TabContainerStub()
        let (session4, _) = try bootColdLaunchSession("EXACT_FIXTURE_PLAN", label: "reentrant-unmount", natives: stub4)
        let nav4 = session4.presenter.navigationHost
        let owner4 = UIViewController()
        let removal = WindowLeaveProbeView()
        nav4.tabController?.view.addSubview(removal)
        XCTAssertNotNil(removal.window)
        var fired4 = false
        removal.onLeave = {
            fired4 = true
            nav4.retireTabs()
        }
        var asked4 = false
        stub4.makeContainer = { _ in
            guard !asked4 else { return nil }
            asked4 = true
            return owner4
        }
        stub4.connect()
        XCTAssertTrue(fired4)
        XCTAssertTrue(nav4.tabOwner !== owner4)
        XCTAssertNil(owner4.parent, "reentrant retirement during unmount must not mount retired owner")
        XCTAssertNil(owner4.viewIfLoaded?.window, "retired owner must not appear on screen")
        session4.destroy()
        sessions.removeAll { $0 === session4 }

        // 5. Reentrant retireTabs + sync inside tabContainer itself serializes askTabContainer so event 3 retires
        // the discarded first handle BEFORE the successor is asked and installed.
        let stub5 = TabContainerStub()
        let (session5, _) = try bootColdLaunchSession("EXACT_FIXTURE_PLAN", label: "reentrant-inside-ask", natives: stub5)
        let nav5 = session5.presenter.navigationHost
        let first5 = UIViewController()
        let next5 = UIViewController()
        var trace5: [String] = []
        var asked5 = 0
        stub5.onTabs = { _, event in
            if event == 3 { trace5.append("end-contents") }
        }
        stub5.makeContainer = { _ in
            asked5 += 1
            trace5.append("ask-\(asked5)")
            if asked5 == 1 {
                nav5.retireTabs()
                nav5.sync(Batch(ops: [], timers: false, motion: false, clock: nil, error: nil))
                return first5
            }
            return next5
        }
        stub5.connect()
        XCTAssertEqual(trace5, ["ask-1", "end-contents", "ask-2"], "outer tabContainer must retire its discarded handle before successor asks")
        XCTAssertTrue(nav5.tabOwner === next5)
        XCTAssertNotNil(next5.viewIfLoaded?.window)
        XCTAssertNil(first5.viewIfLoaded?.window)
        stub5.onTabs = nil
        session5.destroy()
        sessions.removeAll { $0 === session5 }

        // 6. Incoming owner's viewDidLoad retiring itself and installing a successor must not leave retired view onscreen.
        let stub6 = TabContainerStub()
        let (session6, _) = try bootColdLaunchSession("EXACT_FIXTURE_PLAN", label: "reentrant-viewdidload", natives: stub6)
        let nav6 = session6.presenter.navigationHost
        let successor6 = UIViewController()
        var retiredOwner6: UIViewController?
        var asked6 = 0
        stub6.makeContainer = { _ in
            asked6 += 1
            if asked6 == 1 {
                let first = RetiringOnLoadContainer {
                    nav6.retireTabs()
                    nav6.sync(Batch(ops: [], timers: false, motion: false, clock: nil, error: nil))
                }
                retiredOwner6 = first
                return first
            }
            return successor6
        }
        stub6.connect()
        let first6 = try XCTUnwrap(retiredOwner6)
        XCTAssertTrue(nav6.tabOwner === successor6)
        XCTAssertNotNil(successor6.viewIfLoaded?.window)
        XCTAssertNil(first6.parent, "retired owner must have no parent after viewDidLoad replacement")
        XCTAssertNil(first6.viewIfLoaded?.window, "retired owner view must not be added onscreen after viewDidLoad replacement")
        session6.destroy()
        sessions.removeAll { $0 === session6 }
    }

    func testColdLaunchDeclinedPreservesMoreListReAdoptsMoreAndMutesAppDelegate() throws {
        // 1. Declining without stealing keeps More's list visible and selected.
        let stub1 = TabContainerStub()
        stub1.makeContainer = { _ in nil }
        let (s1, _) = try bootColdLaunchSession("EXACT_MORE_TABS_PLAN", label: "decline-more-list", natives: stub1)
        let nav1 = s1.presenter.navigationHost
        let old1 = try XCTUnwrap(nav1.tabController)
        let more1 = try XCTUnwrap(nav1.more)
        old1.selectedViewController = more1
        old1.delegate?.tabBarController?(old1, didSelect: more1)
        old1.view.layoutIfNeeded()
        XCTAssertTrue(old1.selectedViewController === more1)
        stub1.connect()
        XCTAssertTrue(old1.selectedViewController === more1, "untouched decline must not dismiss More list")
        XCTAssertTrue(more1.view.isDescendant(of: old1.view), "More list must remain mounted")
        s1.destroy()
        sessions.removeAll { $0 === s1 }

        // 2. Stealing Home while sixth tab under More is selected AND tabs are reordered/customizable
        // preserves routerTab == 5, sixth tab selection, custom order, customizableViewControllers, and re-adopts More.
        let stub2 = TabContainerStub()
        let thief2 = UIViewController()
        var reordered2: [UIViewController] = []
        var expectedEditable2: [UIViewController] = []
        var sixth2: UIViewController?
        stub2.makeContainer = { stacks in
            if let first = stacks.first {
                thief2.addChild(first)
                first.didMove(toParent: thief2)
            }
            return nil
        }
        let (s2, _) = try coldLaunchDeclinedFixture("EXACT_MORE_TABS_PLAN", natives: stub2) { session in
            let nav = session.presenter.navigationHost
            let tc = try XCTUnwrap(nav.tabController)
            var order = try XCTUnwrap(tc.viewControllers)
            order.swapAt(0, 3)
            tc.setViewControllers(order, animated: false)
            tc.customizableViewControllers = [order[1]]
            reordered2 = order
            expectedEditable2 = [order[1]]
            let sixth = try XCTUnwrap(nav.tabPanels.last.flatMap { nav.tabStacks[$0] })
            sixth2 = sixth
            try self.tapNode(session, "tab-six")
            self.waitFor("sixth tab selected under More before decline") {
                nav.routerTab == 5 && nav.more != nil && sixth.parent === nav.more
            }
        }
        let nav2 = s2.presenter.navigationHost
        let tc2 = try XCTUnwrap(nav2.tabController)
        XCTAssertEqual(nav2.routerTab, 5, "decline restore must not route away from More's sixth tab to Home")
        XCTAssertTrue(tc2.selectedViewController === sixth2, "sixth tab must stay selected after decline restore")
        XCTAssertTrue(nav2.more === tc2.moreNavigationController, "restored >5-tab bar must adopt its live moreNavigationController")
        XCTAssertEqual(tc2.viewControllers?.map(ObjectIdentifier.init), reordered2.map(ObjectIdentifier.init),
                       "decline restore must preserve user-reordered tab order")
        XCTAssertEqual(tc2.customizableViewControllers?.map(ObjectIdentifier.init), expectedEditable2.map(ObjectIdentifier.init),
                       "decline restore must preserve customizableViewControllers")
        s2.destroy()
        sessions.removeAll { $0 === s2 }

        // 3. Declining after stealing on UITab bar mutes app delegate so synthetic placeholder never leaks.
        if #available(iOS 18.0, *) {
            let stub3 = TabContainerStub()
            let delegateSpy = TabDelegateSpy()
            let thief3 = UIViewController()
            weak var weakSession3: ExactSession?
            stub3.onTabs = { _, event in
                if event == 0 { weakSession3?.presenter.navigationHost.tabProxy?.give(delegateSpy) }
            }
            stub3.makeContainer = { stacks in
                if let first = stacks.first {
                    thief3.addChild(first)
                    first.didMove(toParent: thief3)
                }
                return nil
            }
            let (s3, _) = try coldLaunchDeclinedFixture("EXACT_SEARCH_TAB_FORMS_PLAN", natives: stub3) { session in
                weakSession3 = session
            }
            XCTAssertTrue(delegateSpy.selectedIdentifiers.isEmpty,
                          "synthetic placeholder UITab must never leak to app delegate (\(delegateSpy.selectedIdentifiers))")
            s3.destroy()
            sessions.removeAll { $0 === s3 }
        }

        // 4. Accepted >5-tab handoff while More shows a tab transfers More's stack and deallocates Exact's TabController.
        let stub4 = TabContainerStub()
        stub4.makeContainer = { stacks in PartialSyncTabContainer(stacks) { _ in } }
        var s4: ExactSession!
        let retired4: WeakBox<UITabBarController> = try autoreleasepool {
            let (booted, _) = try bootColdLaunchSession("EXACT_MORE_TABS_PLAN", label: "accept-more", natives: stub4)
            s4 = booted
            let nav = booted.presenter.navigationHost
            let sixth = try XCTUnwrap(nav.tabPanels.last.flatMap { nav.tabStacks[$0] })
            try tapNode(booted, "tab-six")
            waitFor("sixth tab active under More before handoff") { nav.more != nil && sixth.parent === nav.more }
            return WeakBox(nav.tabController)
        }
        stub4.connect()
        let nav4 = s4.presenter.navigationHost
        waitFor("app container took ownership from More") {
            nav4.tabController == nil && nav4.tabOwner is PartialSyncTabContainer
        }
        XCTAssertNil(retired4.value, "Exact TabController showing More must deallocate after accepted handoff")
        XCTAssertNil(nav4.more)
        let sixth4 = try XCTUnwrap(nav4.tabPanels.last.flatMap { nav4.tabStacks[$0] })
        XCTAssertTrue(sixth4.parent === nav4.tabOwner)
        s4.destroy()
        sessions.removeAll { $0 === s4 }
    }

    private func renderedLabels(in view: UIView) -> [String] {
        var result: [String] = []
        if let label = view as? UILabel, let text = label.text, !text.isEmpty { result.append(text) }
        for subview in view.subviews { result += renderedLabels(in: subview) }
        return result
    }

    private func bootColdLaunchSession(_ key: String, label: String, natives: TabContainerStub) throws -> (ExactSession, UIWindow) {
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

    private func coldLaunchDeclinedFixture(
        _ key: String,
        natives: TabContainerStub,
        waitForDecline: Bool = true,
        beforeConnect: ((ExactSession) throws -> Void)? = nil
    ) throws -> (ExactSession, String?) {
        let (session, window) = try bootColdLaunchSession(key, label: "decline-\(key)", natives: natives)
        try beforeConnect?(session)
        let navigation = session.presenter.navigationHost
        // Record only the identifier so tab 0 is not strongly retained across `detachBuiltTabsForHandoff`.
        let originalFirstTabID: String? = if #available(iOS 18.0, *) { navigation.tabController?.tabs.first?.identifier } else { nil }
        natives.connect()
        if waitForDecline {
            waitFor("\(key): tabContainer asked and declined") {
                navigation.tabContainerAsked && navigation.tabController != nil
            }
        }
        window.layoutIfNeeded()
        return (session, originalFirstTabID)
    }

    private func coldLaunchFixture(
        _ key: String,
        natives: TabContainerStub,
        onRetiredBox: ((WeakBox<UITabBarController>) -> Void)? = nil
    ) throws -> (ExactSession, WeakBox<UITabBarController>) {
        var session: ExactSession!
        let retired: WeakBox<UITabBarController> = try autoreleasepool {
            let (booted, _) = try bootColdLaunchSession(key, label: "cold-\(key)", natives: natives)
            session = booted
            return WeakBox(booted.presenter.navigationHost.tabController)
        }
        onRetiredBox?(retired)
        natives.connect()
        let navigation = session.presenter.navigationHost
        waitFor("\(key): app container took ownership in replayTabs") {
            navigation.tabController == nil && navigation.tabOwner?.viewIfLoaded?.window != nil
        }
        return (session, retired)
    }

    private let nothingBeneath = "tabs: back() refused: nothing is beneath the top of the stack in front"

    /// Detail pushed on Home's stack, and the push settled.
    private func pushDetail(_ session: ExactSession, _ home: UINavigationController) throws {
        try tapNode(session, "detail")
        waitFor("Detail is pushed") { home.viewControllers.count == 2 && !session.presenter.navigationHost.inTransition }
    }

    /// The container's Back, and that Exact queued it.
    private func goBack(_ owner: UIViewController, file: StaticString = #filePath, line: UInt = #line) {
        owner.perform(Selector(("goBack")))
        XCTAssertEqual(owner.value(forKey: "intentTaken") as? Bool, true, "queued", file: file, line: line)
    }

    /// The fixture container's segmented control.
    private func segmentedControl(_ owner: UIViewController) throws -> UISegmentedControl {
        try XCTUnwrap(owner.view.subviews.compactMap { $0 as? UISegmentedControl }.first)
    }

    private func fixture(_ label: String) throws -> ExactSession {
        let env = ProcessInfo.processInfo.environment
        let plan = try Data(contentsOf: URL(fileURLWithPath: try XCTUnwrap(env["EXACT_FIXTURE_PLAN"], "build.mjs --test --ios compiles EXACT_FIXTURE_PLAN")))
        let session = ExactApp.shared.makeSession(label: label)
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
        self.window = window
        XCTAssertNil(session.boot(plan: plan, size: frame.size).error)
        view.frame = host.view.bounds
        view.layoutIfNeeded()
        session.nativeViews!.installArtifact(try XCTUnwrap(env["EXACT_FIXTURE_MODULE"], "build.mjs --test --ios builds the fixture's module"))
        waitFor("the app's container holds the tabs") {
            let navigation = session.presenter.navigationHost
            return navigation.tabController == nil && navigation.tabOwner?.viewIfLoaded?.window != nil
                && navigation.primaryNavigation?.viewIfLoaded?.window != nil && !Agent(session: session).nativeInFlight()
        }
        return session
    }

    /// How many lines of the session's journal hold `line`.
    private func journal(_ session: ExactSession, _ line: String) -> Int {
        session.agent(#"{"op":"logs","since":0}"#).components(separatedBy: line).count - 1
    }

    func testProtectDisplayedTabBarsLeavesUnrelatedAppStandaloneBarUntouched() throws {
        guard #available(iOS 18.0, *) else { throw XCTSkip("UITab requires iOS 18") }
        guard hostedWindowScene() != nil else { throw missing("scene", "requires hosted window scene") }
        let stub = TabContainerStub()
        let (session, window) = try bootColdLaunchSession("EXACT_SEARCH_TAB_FORMS_PLAN", label: "unrelated-app-bar", natives: stub)
        let appBar = CountingSetItemsTabBar(frame: CGRect(x: 0, y: 500, width: 320, height: 49))
        let appItem = UITabBarItem(title: "AppOnly", image: nil, tag: 0)
        appBar.items = [appItem]
        stub.makeContainer = { stacks in
            let tbc = UITabBarController()
            let tabs = stacks.enumerated().map { idx, vc in
                UITab(title: "T\(idx)", image: nil, identifier: "app.only.\(idx)") { _ in vc }
            }
            tbc.setTabs(tabs, animated: false)
            tbc.view.addSubview(appBar)
            return tbc
        }
        autoreleasepool { stub.connect() }
        window.layoutIfNeeded(); waitForMainQueue()
        appBar.setItemsCalls = 0
        appItem.title = "AppEdited"
        appBar.layoutIfNeeded()
        XCTAssertEqual(appBar.setItemsCalls, 0, "unrelated app-only standalone UITabBar must not be rebuilt by Exact")
        appBar.removeFromSuperview()
        stub.makeContainer = nil
        session.destroy()
        sessions.removeAll { $0 === session }
    }

    func testRetiringBarGuardDoesNotScanScenesOrMutateUnrelatedTabBarController() throws {
        guard #available(iOS 18.0, *) else { throw XCTSkip("UITab requires iOS 18") }
        guard let scene = hostedWindowScene() else { throw missing("scene", "requires hosted window scene") }
        let win = UIWindow(windowScene: scene)
        win.frame = CGRect(x: 0, y: 0, width: 390, height: 844)
        let field1 = UITextField(frame: CGRect(x: 16, y: 80, width: 200, height: 36))
        let tbc = FocusClaimingTabsController()
        let vc0 = UIViewController()
        vc0.view.addSubview(field1)
        let tab0 = UITab(title: "A", image: nil, identifier: "reconcile.resp.a") { _ in vc0 }
        tbc.setTabs([tab0], animated: false)
        win.rootViewController = tbc
        win.makeKeyAndVisible()
        win.layoutIfNeeded()
        XCTAssertTrue(field1.becomeFirstResponder())
        var setTabsCalls = 0
        tbc.onSetTabs = { _ in setTabsCalls += 1 }
        let items = tbc.tabBar.items ?? []
        XCTAssertFalse(items.isEmpty)
        autoreleasepool {
            let retiringBar = UITabBar()
            NavigationHost.protectTabBarItems(items, bar: retiringBar)
        }
        XCTAssertEqual(setTabsCalls, 0, "retiring bar dealloc must never call setTabs on an unrelated UITabBarController")
        XCTAssertTrue(field1.isFirstResponder, "retiring bar dealloc must preserve unrelated controller focus")
        win.isHidden = true; win.rootViewController = nil; win.windowScene = nil
    }

    func testDeclinedSplitTabWithRetainedUITabPreservesOpenInspector() throws {
        guard #available(iOS 26.0, *) else { throw XCTSkip("split inspector requires iOS 26") }
        guard hostedWindowScene() != nil else { throw missing("scene", "requires hosted window scene") }
        let stub = TabContainerStub()
        let (session, window) = try bootColdLaunchSession("EXACT_SPLIT_TABS_PLAN", label: "split-inspector-decline", natives: stub)
        window.frame = CGRect(x: 0, y: 0, width: 1100, height: 800)
        let nav = session.presenter.navigationHost
        let root = try XCTUnwrap(nav.container)
        let tabs = try XCTUnwrap(NavigationTabs.of(root, session.presenter))
        session.presenter.apply(wireBatch([["op": "props", "id": Int(tabs.tabs[1].id), "set": ["rel": "search"]]]))
        waitFor("UITab mode active with SplitIOS tab 0") {
            nav.usesBuiltTabs && nav.tabController?.tabs.isEmpty == false && nav.split != nil
        }
        let split = try XCTUnwrap(nav.split)
        split.controller.traitOverrides.horizontalSizeClass = .regular
        window.layoutIfNeeded()
        waitFor("split expanded") { !split.controller.isCollapsed }
        let northID = try XCTUnwrap(session.presenter.views.values.first(where: { $0.props["testId"] == "library-North" })?.id)
        session.presenter.press(northID)
        waitFor("detail pushed") { split.shown.count == 2 }
        let openNotesID = try XCTUnwrap(session.presenter.views.values.first(where: { $0.props["testId"] == "open-notes" })?.id)
        session.presenter.press(openNotesID)
        waitFor("notes pushed") { split.shown.count == 3 }
        let notesRoute = try XCTUnwrap(split.shown.last?.node)
        session.presenter.apply(wireBatch([["op": "props", "id": Int(notesRoute.id),
                                            "set": ["navigationPresentation": "modal", "navigationInspector": "true"]]]))
        waitFor("inspector open before decline") { split.inspecting != nil && split.inspector != nil }
        let inspectorRoute = try XCTUnwrap(split.inspecting)
        var retainedTab0: UITab?
        var inspectorHatchesBeforeAsk = 0
        var asked = false
        stub.onRoute = { _, controller, _ in
            if !asked, controller === inspectorRoute { inspectorHatchesBeforeAsk += 1 }
        }
        stub.onTabs = { obj, event in
            if event == 0, let tbc = obj as? UITabBarController { retainedTab0 = tbc.tabs.first }
        }
        stub.makeContainer = { _ in asked = true; return nil }
        autoreleasepool { stub.connect() }
        window.layoutIfNeeded(); waitForMainQueue()
        XCTAssertNotNil(retainedTab0)
        XCTAssertEqual(inspectorHatchesBeforeAsk, 0, "migrating split inspector during unpin must not fire routeHatch before tabContainer")
        XCTAssertNotNil(nav.split?.inspecting, "declined split handoff with retained UITab must preserve open inspector")
        XCTAssertNotNil(nav.split?.inspector, "declined split handoff must keep inspector column stack")
        stub.onRoute = nil; stub.onTabs = nil; stub.makeContainer = nil
        session.destroy(); sessions.removeAll { $0 === session }
    }

    func testDrawnTabContainerSelectRechecksSelectionAndExplicitResignUnderFocusableAncestor() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "requires hosted window scene") }
        // 1. DrawnTabContainer A->B where A.viewWillDisappear selects C must not deliver viewDidAppear to B.
        do {
            let win = UIWindow(windowScene: scene)
            win.frame = CGRect(x: 0, y: 0, width: 320, height: 480)
            let drawn = DrawnTabContainer()
            let vcB = AppearCountingController(), vcC = AppearCountingController()
            let vcA = DisappearRedirectController { [weak drawn] in drawn?.select(2) }
            win.rootViewController = drawn; win.makeKeyAndVisible()
            drawn.setViewControllers([vcA, vcB, vcC], selected: 0)
            win.layoutIfNeeded()
            drawn.select(1)
            win.layoutIfNeeded()
            XCTAssertTrue(drawn.selectedViewController === vcC, "redirect to C in A.viewWillDisappear must stick")
            XCTAssertEqual(vcB.willAppear, 0, "skipped B must not receive viewWillAppear")
            XCTAssertEqual(vcB.didAppear, 0, "skipped B must not receive viewDidAppear")
            XCTAssertEqual(vcC.willAppear, 1); XCTAssertEqual(vcC.didAppear, 1)
            win.isHidden = true; win.rootViewController = nil; win.windowScene = nil
        }
        // 2. Explicit resign vs involuntary removal under a focusable NodeView ancestor (even with
        // view detachment) and under a custom focusable UIView ancestor.
        for explicit in [true, false] {
            let stub = TabContainerStub()
            let (session, window) = try bootColdLaunchSession("EXACT_FIXTURE_PLAN", label: "focusable-node-\(explicit)", natives: stub)
            let selected = try XCTUnwrap(session.presenter.navigationHost.tabController?.selectedViewController)
            let focusableNode = try XCTUnwrap(session.presenter.views.values.first(where: {
                $0.canBecomeFirstResponder && $0.isDescendant(of: selected.view)
            }))
            let field = UITextField(frame: CGRect(x: 0, y: 0, width: 200, height: 40))
            focusableNode.addSubview(field)
            window.layoutIfNeeded()
            XCTAssertTrue(focusableNode.canBecomeFirstResponder)
            XCTAssertTrue(field.becomeFirstResponder())
            stub.makeContainer = { stacks in
                if explicit { XCTAssertTrue(field.resignFirstResponder()) }
                stacks[0].view.removeFromSuperview()
                return nil
            }
            autoreleasepool { stub.connect() }
            window.layoutIfNeeded()
            XCTAssertEqual(field.isFirstResponder, !explicit,
                           "focusable NodeView ancestor explicit=\(explicit) must leave isFirstResponder=\(!explicit)")
            field.removeFromSuperview()
            stub.makeContainer = nil
            session.destroy(); sessions.removeAll { $0 === session }
        }
        for explicit in [true, false] {
            let stub = TabContainerStub()
            let (session, window) = try bootColdLaunchSession("EXACT_FIXTURE_PLAN", label: "focusable-anc-\(explicit)", natives: stub)
            let selected = try XCTUnwrap(session.presenter.navigationHost.tabController?.selectedViewController)
            let ancestor = FocusableAncestorView(frame: CGRect(x: 16, y: 120, width: 240, height: 60))
            let field = UITextField(frame: ancestor.bounds)
            ancestor.addSubview(field); selected.view.addSubview(ancestor)
            window.layoutIfNeeded()
            XCTAssertTrue(field.becomeFirstResponder())
            stub.makeContainer = { stacks in
                if explicit { XCTAssertTrue(field.resignFirstResponder()) }
                else { stacks[0].view.removeFromSuperview() }
                return nil
            }
            autoreleasepool { stub.connect() }
            window.layoutIfNeeded()
            XCTAssertEqual(field.isFirstResponder, !explicit,
                           "custom focusable ancestor explicit=\(explicit) must leave isFirstResponder=\(!explicit)")
            ancestor.removeFromSuperview()
            stub.makeContainer = nil
            session.destroy(); sessions.removeAll { $0 === session }
        }
    }
}

private final class DelegateCountingLayer: CALayer {
    var delegateReads = 0
    override var delegate: (any CALayerDelegate)? {
        get { delegateReads += 1; return super.delegate }
        set { super.delegate = newValue }
    }
}

private final class CountingSetItemsTabBar: UITabBar {
    var setItemsCalls = 0
    override func setItems(_ items: [UITabBarItem]?, animated: Bool) {
        setItemsCalls += 1
        super.setItems(items, animated: animated)
    }
}

@available(iOS 18.0, *)
private final class FocusClaimingTabsController: UITabBarController {
    var onSetTabs: (([UITab]) -> Void)?
    override func setTabs(_ tabs: [UITab], animated: Bool) {
        super.setTabs(tabs, animated: animated)
        onSetTabs?(tabs)
    }
}

private final class AppearCountingController: UIViewController {
    var willAppear = 0, didAppear = 0
    override func viewWillAppear(_ animated: Bool) { super.viewWillAppear(animated); willAppear += 1 }
    override func viewDidAppear(_ animated: Bool) { super.viewDidAppear(animated); didAppear += 1 }
}

private final class DisappearRedirectController: UIViewController {
    private let onWillDisappear: () -> Void
    init(_ onWillDisappear: @escaping () -> Void) { self.onWillDisappear = onWillDisappear; super.init(nibName: nil, bundle: nil) }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    override func viewWillDisappear(_ animated: Bool) { super.viewWillDisappear(animated); onWillDisappear() }
}

private final class FocusableAncestorView: UIView {
    override var canBecomeFirstResponder: Bool { true }
}

private final class WeakBox<T: AnyObject> {
    weak var value: T?
    init(_ value: T?) { self.value = value }
}

private final class WindowLeaveProbeView: UIView {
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

private final class TabDelegateSpy: NSObject, UITabBarControllerDelegate {
    var selectedIdentifiers: [String] = []
    @available(iOS 18.0, *)
    func tabBarController(_ tabBarController: UITabBarController, didSelectTab selectedTab: UITab, previousTab: UITab?) {
        selectedIdentifiers.append(selectedTab.identifier)
        if let previousTab { selectedIdentifiers.append(previousTab.identifier) }
    }
}

@available(iOS 18.0, *)
private final class LazyUITabsContainer: UIViewController {
    let tabs = UITabBarController()
    private let stacks: [UIViewController]
    private let onLoad: ([UIViewController?], [UITab?]) -> Void
    init(_ stacks: [UIViewController], onLoad: @escaping ([UIViewController?], [UITab?]) -> Void) {
        self.stacks = stacks
        self.onLoad = onLoad
        super.init(nibName: nil, bundle: nil)
    }
    required init?(coder: NSCoder) { nil }
    override func viewDidLoad() {
        super.viewDidLoad()
        onLoad(stacks.map(\.parent), stacks.map(\.tab))
        let made = stacks.enumerated().map { index, stack in
            UITab(title: "Tab \(index)", image: nil, identifier: "app-tab-\(index)") { _ in stack }
        }
        tabs.setTabs(made, animated: false)
        if let first = made.first { tabs.selectedTab = first }
        addChild(tabs)
        tabs.view.frame = view.bounds
        tabs.view.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        view.addSubview(tabs.view)
        tabs.didMove(toParent: self)
    }
}

private final class LazySplitTabContainer: UIViewController {
    let stacks: [UIViewController]
    let split = UISplitViewController(style: .doubleColumn)
    private let onLoad: ([UIViewController?], [UITabBarController?]) -> Void

    init(_ stacks: [UIViewController], onLoad: @escaping ([UIViewController?], [UITabBarController?]) -> Void) {
        self.stacks = stacks
        self.onLoad = onLoad
        super.init(nibName: nil, bundle: nil)
        split.preferredSplitBehavior = .tile
        split.traitOverrides.horizontalSizeClass = .regular
    }

    required init?(coder: NSCoder) { nil }

    override func viewDidLoad() {
        super.viewDidLoad()
        let tabOwners: [UITabBarController?] = stacks.map { vc in
            if #available(iOS 18.0, *) { return vc.tab?.tabBarController }
            return nil
        }
        onLoad(stacks.map(\.parent), tabOwners)
        if stacks.count >= 2 {
            split.setViewController(stacks[0], for: .primary)
            split.setViewController(stacks[1], for: .secondary)
        }
        addChild(split)
        split.view.frame = view.bounds
        split.view.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        view.addSubview(split.view)
        split.didMove(toParent: self)
    }
}

private final class UnloadedCustomBarContainer: UIViewController {
    let stacks: [UIViewController]
    let bar = UITabBar(frame: CGRect(x: 0, y: 0, width: 390, height: 49))
    init(_ stacks: [UIViewController]) {
        self.stacks = stacks
        super.init(nibName: nil, bundle: nil)
        if let first = stacks.first {
            addChild(first)
            first.didMove(toParent: self)
            bar.items = [first.tabBarItem]
        }
    }
    required init?(coder: NSCoder) { nil }
    override func viewDidLoad() {
        super.viewDidLoad()
        if let first = stacks.first {
            first.view.frame = view.bounds
            view.addSubview(first.view)
        }
        bar.frame = CGRect(x: 0, y: view.bounds.height - 49, width: view.bounds.width, height: 49)
        bar.autoresizingMask = [.flexibleWidth, .flexibleTopMargin]
        view.addSubview(bar)
    }
}

final class RetiringOnLoadContainer: UIViewController {
    private let onLoad: () -> Void
    init(_ onLoad: @escaping () -> Void) {
        self.onLoad = onLoad
        super.init(nibName: nil, bundle: nil)
    }
    required init?(coder: NSCoder) { nil }
    override func viewDidLoad() {
        super.viewDidLoad()
        onLoad()
    }
}

private final class PartialSyncTabContainer: UIViewController {
    let stacks: [UIViewController]
    private let onLoad: ([UIViewController?]) -> Void

    init(_ stacks: [UIViewController], onLoad: @escaping ([UIViewController?]) -> Void) {
        self.stacks = stacks
        self.onLoad = onLoad
        super.init(nibName: nil, bundle: nil)
        if let first = stacks.first {
            addChild(first)
            first.didMove(toParent: self)
        }
    }

    required init?(coder: NSCoder) { nil }

    override func viewDidLoad() {
        super.viewDidLoad()
        onLoad(stacks.map(\.parent))
        for stack in stacks {
            let added = stack.parent !== self
            if added { addChild(stack) }
            stack.view.frame = view.bounds
            view.addSubview(stack.view)
            if added { stack.didMove(toParent: self) }
        }
    }
}

final class TabContainerStub: NativeModuleHosting {
    var onTabs: ((AnyObject?, UInt32) -> Void)?
    var onNavigation: ((AnyObject, Bool) -> Void)?
    var onRoute: ((RouteHatchEvent, AnyObject, AnyObject?) -> Void)?
    var makeContainer: (([UIViewController]) -> UIViewController?)?
    var onTabsEvent: ((AnyObject?, UInt32, Int) -> Void)?
    var hasTabContainerHatchOverride: Bool?
    var offeredTabNodes: [[UInt32]] = []
    var refreshedTabNodes: [[UInt32]] = []
    private(set) var hatchesConnected = false
    weak var session: ExactSession?
    var diagnostics: (any HatchDiagnosing)? { nil }
    var hatchIncarnation: UInt32 { 1 }
    var isEmpty: Bool { false }
    var hasAppModule: Bool { true }
    var onHatchesConnected: (() -> Void)?
    var activationQueued: Bool { false }
    var quitWorkPending: Bool { false }
    var ownsWindow = false
    var ownsProcess = false
    func artifactFailure() -> String? { nil }
    var firstFrameTags: Set<String> { [] }
    var holds: ((NodeView) -> Bool)?
    var measured: ((String, TimeInterval) -> Void)?
    func installAppModule() {}
    func prepareAppModule() {}
    func connect() {
        hatchesConnected = true
        onHatchesConnected?()
    }
    func activateAfterCommit(_ live: @escaping () -> Bool) {}
    func loadIfNeeded() {}
    func endViewBindings() {}
    func destroyModule() {}
    func sessionViewChanged() {}
    func willQuit() {}
    func formaMoved() {}
    func imageEntry() -> (UnsafeMutableRawPointer, PackageImageFn)? { nil }
    func authenticator() -> (UnsafeMutableRawPointer, PresenceAuthenticateFn)? { nil }
    func hatchSeq(_ seq: UInt64) {}
    func resetHatchClock() {}
    func beginHatchCommand() {}
    func refreshHatchClock(at now: Double) -> String? { nil }
    var hatchNextAfter: Double? { nil }
    var hatchNextInstant: Double? { nil }
    func fireHatchClock(at now: Double) -> String? { nil }
    func hatchesPresented(_ now: Double) -> Bool { false }
    var liveTickets: Int { 0 }
    func scopesChanged() {}
    func flushScopes() {}
    func windowLeaving(_ window: FocusWindow?) {}
    var hasTabContainerHatch: Bool { hasTabContainerHatchOverride ?? hatchesConnected }
    func tabsHatch(_ controller: AnyObject?, event: UInt32, index: Int) {
        onTabs?(controller, event)
        onTabsEvent?(controller, event, index)
    }
    func tabContainerHatch(names: [String], nodes: [UInt32], selected: Int, controllers: [AnyObject]) -> AnyObject? {
        offeredTabNodes.append(nodes)
        return makeContainer?(controllers.compactMap { $0 as? UIViewController })
    }
    func tabNodesChanged(_ nodes: [UInt32]) {
        refreshedTabNodes.append(nodes)
    }
    func navigationHatch(_ controller: AnyObject, built: Bool, showsBar: Bool, label: String) -> Bool {
        onNavigation?(controller, built)
        return showsBar
    }
    func routeHatch(_ event: RouteHatchEvent, controller: AnyObject, navigation: AnyObject?, scroll: AnyObject?, key: String, dataset: String?) {
        onRoute?(event, controller, navigation)
    }
    func toolbarHatch(_ toolbar: AnyObject, window: AnyObject) {}
    func create(owner: NodeView) {}
    func update(_ owner: NodeView) {}
    func syncSafeArea(_ owner: NodeView, terms: ScrollTerms?) {}
    func destroy(id: UInt32) {}
    func laidOut(_ owner: NodeView) {}
    func release(_ owner: NodeView) {}
    func recycleFar(hide: CGFloat, release: CGFloat, _ distance: (NodeView) -> CGFloat?) -> [NodeView] { [] }
    var snapshotViews: [UInt32: NativePlatformView] { [:] }
    func snapshots() -> [UInt32: NativeImage] { [:] }
    func decorate(_ tree: [String: Any]) -> [String: Any] { tree }
    func redrawForCapture() {}
    var observation: [String: Any] { [:] }
    func speaksForItself(_ owner: NodeView) -> Bool { false }
    func declined(_ owner: NodeView, at point: CGPoint, with event: UIEvent?) -> Bool { false }
    func refreshWorldGeometry() {}
    var hasScreens: Bool { false }
    func setScreensMounted(_ mounted: Bool, in subtree: UIView) {}
    func prepareScreenMove(_ subtree: UIView, into container: UIView) -> (() -> Void)? { nil }
    func retryWaitingScreens(in subtree: NodeView) {}
    func moved(_ subtree: NodeView) {}
    func leaving(_ subtree: NodeView) {}
    func resize(_ owner: NodeView, inAnimation resize: () -> Void) { resize() }
}
#endif
