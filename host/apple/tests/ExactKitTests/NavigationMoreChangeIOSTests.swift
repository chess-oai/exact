#if os(iOS)
import UIKit
import XCTest
@testable import ExactKit
@testable import ExactNavigation

/// UIKit changing which tabs its bar and More hold, within its container's trait change (LLP 1075.003 §9.16): laid out or
/// sized before the end, the container can keep a More that UIKit let go, as a tab.
extension NavigationMoreIOSTests {
    /// UIKit moves a tab's root into More, and out again, between the start and the end of what Exact takes for its change,
    /// and leaves the app's tabs, and the router's tab, as they were.
    func testUIKitMovesATabsRoutesWithinItsContainersTraitChange() throws {
        final class Moved: UIViewController {
            weak var host: NavigationHost?
            var changes: [Int] = []
            override func willMove(toParent parent: UIViewController?) {
                super.willMove(toParent: parent)
                if parent != nil, let tabs = host?.tabController as? TabController { changes.append(tabs.changes) }
            }
        }
        let (session, tabs, more) = try moreFixture("more-trait-change")
        let navigation = session.presenter.navigationHost, all = tabs.viewControllers ?? []
        tapTab(tabs, of: more)
        pickRow(tabs, 4)
        waitFor("the router follows Five, whose root More holds") { navigation.routerTab == 4 && more.stackRoutes.count == 1 && more.transitionCoordinator == nil }
        let root = try XCTUnwrap(more.stackRoutes.first as? RouteController)
        let settled = { !navigation.inTransition && !navigation.syncScheduled }
        waitFor("the router's projection", settled)
        for (width, holder) in [(UIUserInterfaceSizeClass.regular, { all[4] }), (.compact, { tabs.moreNavigationController })] {
            if width == .regular { try showAllTabs(tabs) } else { setSizeClasses(tabs, horizontal: width) }
            waitFor("UIKit moves Five's root, and Exact follows") { root.navigationController === holder() && settled() }
            XCTAssertTrue(tabs.selectedViewController === all[4], "UIKit stays on Five")
            XCTAssertTrue(tabs.viewControllers?.elementsEqual(all, by: ===) == true, "the app's tabs, and no More among them")
            XCTAssertEqual(navigation.routerTab, 4)
        }
        // A controller of the test's own in the last tab's place, which says when UIKit moves it
        setSizeClasses(tabs, horizontal: .regular)
        let moved = Moved(), stack = UINavigationController(rootViewController: moved)
        tabs.setViewControllers(all.dropLast() + [stack], animated: false)
        tabs.selectedViewController = stack
        tabs.view.layoutIfNeeded()
        moved.host = navigation
        for (width, holder) in [(UIUserInterfaceSizeClass.compact, { tabs.moreNavigationController }), (.regular, { stack })] {
            moved.changes = []
            setSizeClasses(tabs, horizontal: width)
            XCTAssertTrue(moved.navigationController === holder(), "UIKit moved the root")
            XCTAssertFalse(moved.changes.isEmpty || moved.changes.contains(0), "within the change: \(moved.changes)")
            XCTAssertEqual((tabs as? TabController)?.changes, 0, "which is over")
        }
    }

    /// A pushed route that hides the tab bar goes with its tab into More and out of it, and hides the bar there; back shows it.
    /// As Exact keeps the bar's hidden state with the flag (iOS 18), UIKit keeps the route itself, and Exact writes nothing back.
    func testARouteThatHidesTheTabBarMovesWithItsTab() throws {
        let (session, tabs, more, full) = try fullUnderMore("more-change-full")
        let navigation = session.presenter.navigationHost, all = tabs.viewControllers ?? [], five = try XCTUnwrap(all[4] as? UINavigationController)
        let root = try XCTUnwrap(more.stackRoutes.first as? RouteController)
        XCTAssertNil(tabs.shownTabBar, "Full hides the tab bar")
        if #available(iOS 18.0, *) { XCTAssertTrue(tabs.isTabBarHidden, "and Exact keeps that state") }
        // (UIKit makes another More once its bar has shown every tab)
        let inMore = { tabs.moreNavigationController }, inFive = { five }
        // Count Exact's writes of Full through each move and what follows it: UIKit's move sets the stacks too
        var writes = 0
        try withNavigationStackWrites(shouldRefuse: { _, _ in false }, observe: { _, routes, _ in
            if navigation.syncing, routes.contains(where: { $0 === full }) { writes += 1 }
        }) {
            try showAllTabs(tabs)
            for (width, holder) in [(UIUserInterfaceSizeClass.regular, inFive), (.compact, inMore), (.regular, inFive)] {
                setSizeClasses(tabs, horizontal: width)
                XCTAssertTrue(holder().topViewController === full, "Full is on top as the move ends")
                waitFor("Exact follows") { settled(navigation) }
                XCTAssertTrue(holder().topViewController === full, "and stays there")
                XCTAssertTrue(full.hidesBottomBarWhenPushed, "as the app's tablist asks")
                XCTAssertNil(tabs.shownTabBar, "and hides the tab bar")
                XCTAssertEqual(navigation.selectedKey, full.key, "the router stays on it")
                XCTAssertTrue(tabs.viewControllers?.elementsEqual(all, by: ===) == true, "the app's tabs, and no More among them")
            }
        }
        if #available(iOS 18.0, *) { XCTAssertEqual(writes, 0, "UIKit keeps Full as it moves the tab: Exact writes nothing back") }
        // A Back in the turn of a move is one still
        if #available(iOS 18.0, *) { XCTAssertTrue(tabs.isTabBarHidden) }
        five.popViewController(animated: false)
        setSizeClasses(tabs, horizontal: .compact)
        waitFor("the router follows back to Five's root") { navigation.selectedKey == root.key && settled(navigation) }
        XCTAssertEqual(navigation.routerTab, 4)
        XCTAssertTrue(inMore().stackRoutes.elementsEqual([root], by: ===), "which More holds alone")
        XCTAssertNotNil(tabs.shownTabBar, "and the tab bar is back")
        XCTAssertFalse(navigation.tablistHidBar)
    }

    /// UIKit's move of a tab between the bar and More takes its pushed route's view out of its window, which resigns the
    /// route's editor: the editor has the focus again once Exact has followed each move, the page never heard it leave, and
    /// the route's bars stay hidden. A trait change that moves nothing carries nothing past its end and owes no sync.
    func testAnEditorKeepsPageFocusAndHiddenBarsWhenItsTabMoves() throws {
        let (session, tabs, five, route, node, editor) = try focusedEditor("more-editor-focus")
        let p = session.presenter, navigation = p.navigationHost, all = try XCTUnwrap(tabs.viewControllers)
        let controller = try XCTUnwrap(tabs as? TabController)
        tabs.traitOverrides.userInterfaceStyle = tabs.traitCollection.userInterfaceStyle == .dark ? .light : .dark
        tabs.view.layoutIfNeeded()
        XCTAssertNil(p.carriedFocus)
        XCTAssertFalse(navigation.resyncOwed, "appearance changes owe no sync")

        var commits: [String] = []
        let onChange = p.onChange
        p.onChange = { _, value in commits.append(value) }
        navigation.whileTabsChange(controller, sizeClassChange: true) {
            XCTAssertTrue(editor.isFirstResponder)
            XCTAssertNotNil(p.carriedFocus)
            p.typed(node.id, "draft", input: false)
            p.commitEdit(node.id, "draft", change: true)
            XCTAssertEqual(commits, ["draft"], "a commit while editing is delivered at once")
        }
        p.onChange = onChange
        XCTAssertNil(p.carriedFocus)
        XCTAssertFalse(navigation.resyncOwed, "a change without a move owes no sync")

        editor.insertText("A note")
        for width: UIUserInterfaceSizeClass in [.compact, .regular] {
            navigation.whileTabsChange(controller, sizeClassChange: false) {
                setSizeClasses(tabs, horizontal: width)
                XCTAssertNotNil(p.carriedFocus, "the nested size-class change arms the carry")
            }
            XCTAssertEqual(p.focusEvents.focused, node.id, "page focus stays while UIKit moves the route")
            let holder = width == .compact ? tabs.moreNavigationController : five
            waitFor("UIKit moves the editor's tab and Exact follows") {
                holder.topViewController === route && editor.window != nil && settled(navigation)
            }
            waitForMainQueue()
            XCTAssertEqual(navigation.selectedKey, route.key)
            XCTAssertTrue(tabs.viewControllers?.elementsEqual(all, by: ===) == true)
            XCTAssertNil(tabs.shownTabBar)
            XCTAssertTrue(holder.isNavigationBarHidden)
            XCTAssertTrue(node.textArea === editor && editor.isFirstResponder)
            XCTAssertEqual(p.focusEvents.focused, node.id)
            XCTAssertNil(p.carriedFocus)
        }
        let blur = "blur view \(node.id) (blurEditor)", change = "change view \(node.id) (changeEditor)"
        XCTAssertEqual(journal(session, blur), 0)
        XCTAssertEqual(journal(session, change), 0)
        p.blurElement(["editor"])
        waitForMainQueue()
        XCTAssertEqual(journal(session, change), 1)
        XCTAssertEqual(journal(session, blur), 1)
        XCTAssertEqual(journal(session, "tabs: viewControllers changed outside Exact"), 0)
    }

    /// The focus is not given back where a `focus()` would not be honoured as the move lands: the app's `blur()` ended the
    /// editing, an ancestor is hidden, or a modal dialog is open over the route. The page hears the blur.
    func testAnEditorDismissedOrCoveredDuringItsTabsMoveLosesPageFocus() throws {
        let (session, tabs, five, route, node, editor) = try focusedEditor("more-editor-dismiss")
        let p = session.presenter, navigation = p.navigationHost
        setSizeClasses(tabs, horizontal: .compact)
        XCTAssertNotNil(p.carriedFocus)
        p.blurElement(["editor"])
        waitFor("the blurred editor is in More") { tabs.moreNavigationController.topViewController === route && settled(navigation) }
        waitForMainQueue()
        XCTAssertFalse(editor.isFirstResponder)
        XCTAssertNil(p.focusEvents.focused)
        XCTAssertNil(p.carriedFocus)
        XCTAssertEqual(journal(session, "blur view \(node.id) (blurEditor)"), 1)

        XCTAssertTrue(editor.becomeFirstResponder())
        setSizeClasses(tabs, horizontal: .regular)
        XCTAssertNotNil(p.carriedFocus)
        XCTAssertEqual(p.focusEvents.focused, node.id)
        let wrap = try self.node(session, "editor-wrap")
        wrap.isHidden = true
        waitFor("the editor is back on the bar") { five.topViewController === route && settled(navigation) }
        waitForMainQueue()
        XCTAssertTrue(wrap.isHidden)
        XCTAssertFalse(editor.isFirstResponder)
        XCTAssertNil(p.focusEvents.focused)
        XCTAssertNil(p.carriedFocus)

        wrap.isHidden = false
        XCTAssertTrue(editor.becomeFirstResponder())
        setSizeClasses(tabs, horizontal: .compact)
        XCTAssertNotNil(p.carriedFocus)
        let dialog = try self.node(session, "editor-dialog")
        let dialogId = try XCTUnwrap(dialog.props["id"])
        p.dialogCommand("showModal", dialogId)
        defer { p.dialogCommand("close", dialogId) }
        XCTAssertEqual(p.menus.openModally(dialog), true, "the modal opens before the carry lands")
        waitForMainQueue("the carry lands after the move's sync")
        XCTAssertTrue(p.inertUnderModalDialog(node))
        XCTAssertFalse(editor.isFirstResponder)
        XCTAssertNil(p.focusEvents.focused)
        XCTAssertNil(p.carriedFocus)
    }

    /// The carry ends, and the page hears the blur, when the tab container is retired before the sync the move owes.
    func testRetiringTabsBeforeAnEditorsMoveLandsReleasesPageFocus() throws {
        let (session, tabs, _, _, node, editor) = try focusedEditor("more-editor-retire")
        let p = session.presenter, navigation = p.navigationHost
        setSizeClasses(tabs, horizontal: .compact)
        XCTAssertTrue(navigation.resyncOwed)
        XCTAssertNotNil(p.carriedFocus)
        XCTAssertEqual(p.focusEvents.focused, node.id)
        navigation.projectionHeld = true
        navigation.retireTabs()
        waitFor("the owed sync rebuilds the tabs") { navigation.tabController != nil && !navigation.resyncOwed }
        waitForMainQueue()
        XCTAssertFalse(editor.isFirstResponder)
        XCTAssertNil(p.focusEvents.focused)
        XCTAssertNil(p.carriedFocus)
    }

    /// More pushes a plain tab's controller whole: its editor keeps the focus the same way.
    func testAnEditorOnAPlainTabKeepsFocusWhenItsTabMoves() throws {
        let (session, tabs, _) = try moreFixture("more-editor-plain")
        let p = session.presenter, navigation = p.navigationHost
        let six = try XCTUnwrap(tabs.tabControllers?[5] as? PlainTab)
        try showAllTabs(tabs)
        try tapNode(session, "tab-six")
        waitFor("Six is on the bar") { navigation.routerTab == 5 && six.route != nil && settled(navigation) }
        let node = try node(session, "six-editor"), editor = try XCTUnwrap(node.textArea)
        XCTAssertTrue(editor.becomeFirstResponder())
        for width: UIUserInterfaceSizeClass in [.compact, .regular] {
            setSizeClasses(tabs, horizontal: width)
            let holder: UIViewController = width == .compact ? tabs.moreNavigationController : tabs
            waitFor("UIKit moves Six and Exact follows") { six.parent === holder && settled(navigation) }
            waitForMainQueue()
            XCTAssertTrue(editor.isFirstResponder)
            XCTAssertEqual(p.focusEvents.focused, node.id)
            XCTAssertNil(p.carriedFocus)
        }
    }

    private func focusedEditor(_ label: String) throws -> (ExactSession, UITabBarController, UINavigationController, RouteController, NodeView, UITextView) {
        let (session, tabs, _) = try moreFixture(label)
        let navigation = session.presenter.navigationHost
        let five = try XCTUnwrap(tabs.viewControllers?[4] as? UINavigationController)
        try showAllTabs(tabs)
        try tapNode(session, "tab-five")
        waitFor("Five is shown on the bar") { tabs.selectedViewController === five && navigation.routerTab == 4 && settled(navigation) }
        try tapNode(session, "open-editor")
        waitFor("the editor is pushed") { five.stackRoutes.count == 2 && settled(navigation) }
        let route = try XCTUnwrap(five.topViewController as? RouteController)
        let node = try node(session, "editor"), editor = try XCTUnwrap(node.textArea)
        XCTAssertTrue(editor.becomeFirstResponder())
        XCTAssertEqual(session.presenter.focusEvents.focused, node.id)
        XCTAssertTrue(five.isNavigationBarHidden)
        waitForMainQueue()
        return (session, tabs, five, route, node, editor)
    }

    /// A hatch's own show of the bar, over a route that hides it by UIKit's flag, stands while that route stays on top: what
    /// UIKit shows as it moves the route's tab between the bar and More, and the same route shown again after the move, as
    /// UIKit shows a route it carried, write nothing.
    func testAHatchsShowOfTheTabBarStandsThroughAMove() throws {
        let (session, tabs, more, full) = try fullUnderMore("more-change-hatch")
        guard #available(iOS 18.0, *) else { throw XCTSkip("iOS 17 keeps no hidden state") }
        let navigation = session.presenter.navigationHost, controller = try XCTUnwrap(tabs as? TabController)
        let root = try XCTUnwrap(more.stackRoutes.first)
        XCTAssertTrue(tabs.isTabBarHidden, "Full hides the bar")
        tabs.setTabBarHidden(false, animated: false)
        navigation.whileTabsChange(controller) { navigation.followTabBarWish(more, for: root, animated: false) }
        navigation.followTabBarWish(more, for: full, animated: false)
        XCTAssertFalse(tabs.isTabBarHidden, "the hatch's show stands")
    }

    /// On a phone a Back from a route that hides the tab bar shows the bar with its transition, as UIKit's flag does: the state
    /// Exact keeps with the flag is shown as the Back's animations start, not once they are over, also once the router has
    /// selected the tab again from another. More's list shows it too.
    func testABackShowsTheTabBarWithItsTransition() throws {
        guard hostedWindowScene() != nil else { throw missing("scene", "More's animated Back runs in a scene's window") }
        let (session, tabs, more, full) = try fullUnderMore("more-change-back")
        guard #available(iOS 18.0, *), tabs.traitCollection.userInterfaceIdiom == .phone else { throw XCTSkip("a phone's tab bar") }
        let navigation = session.presenter.navigationHost
        XCTAssertTrue(tabs.isTabBarHidden, "Full hides the bar, and Exact keeps that state")
        UIView.setAnimationsEnabled(true)
        defer { UIView.setAnimationsEnabled(false) }
        more.popViewController(animated: true)
        // Read the bar as the Back's animations run: UIKit starts the Back, and sends `willShow`, at the next layout
        var hiddenAsItRuns: Bool?
        let coordinator = try XCTUnwrap(more.transitionCoordinator, "a Back under way")
        XCTAssertTrue(coordinator.animate(alongsideTransition: { _ in hiddenAsItRuns = tabs.isTabBarHidden }), "UIKit takes the observer")
        waitFor("the Back runs") { hiddenAsItRuns != nil }
        XCTAssertEqual(hiddenAsItRuns, false, "shows the bar as it starts")
        waitFor("the router follows back") { navigation.selectedKey != full.key && settled(navigation) }
        XCTAssertNotNil(tabs.shownTabBar)
        XCTAssertFalse(navigation.tablistHidBar)

        // A root whose tablist Exact does not know yet is left to the Back's end, which shows the bar for it then
        let (unknown, unknownTabs, unknownMore, _) = try fullUnderMore("more-change-back-unknown")
        (unknownMore.stackRoutes.first as? RouteController)?.tablistHidden = nil
        unknownMore.popViewController(animated: true)
        var unknownAsItRuns: Bool?
        XCTAssertTrue(try XCTUnwrap(unknownMore.transitionCoordinator).animate(alongsideTransition: { _ in unknownAsItRuns = unknownTabs.isTabBarHidden }))
        waitFor("that Back runs") { unknownAsItRuns != nil }
        XCTAssertEqual(unknownAsItRuns, true, "still hidden as it starts")
        waitFor("the router follows back to the root, and its end shows the bar") {
            unknownMore.stackRoutes.count == 1 && !unknownTabs.isTabBarHidden && settled(unknown.presenter.navigationHost)
        }

        // The router's selection of Five again from Home, whose routes More shows, and a Back from Full there
        let (again, againTabs, againMore, _) = try fullUnderMore("more-change-back-again")
        let againNavigation = again.presenter.navigationHost
        again.presenter.press(try node(again, "tab-home").id)
        waitFor("the router and UIKit on Home") { againNavigation.routerTab == 0 && againTabs.selectedViewController === againTabs.tabControllers?[0] && settled(againNavigation) }
        again.presenter.press(try node(again, "tab-five").id)
        waitFor("the router on Five") { againNavigation.routerTab == 4 && !againNavigation.inTransition && !againNavigation.tabSelectionInFlight }
        waitForMainQueue()
        XCTAssertEqual(againMore.stackRoutes.count, 2, "More shows Full")
        XCTAssertTrue(againTabs.isTabBarHidden, "Full hides the bar")
        againMore.popViewController(animated: true)
        var againAsItRuns: Bool?
        XCTAssertTrue(try XCTUnwrap(againMore.transitionCoordinator).animate(alongsideTransition: { _ in againAsItRuns = againTabs.isTabBarHidden }))
        waitFor("that Back runs") { againAsItRuns != nil }
        XCTAssertEqual(againAsItRuns, false, "shown as it starts")
        waitFor("the router follows back") { againMore.stackRoutes.count == 1 && settled(againNavigation) }

        // More's own pop to its list, from Full, shows the bar for the list
        let (listed, listedTabs, listedMore, _) = try fullUnderMore("more-change-back-list")
        XCTAssertTrue(listedTabs.isTabBarHidden)
        listedMore.popToRootViewController(animated: false)
        waitFor("More shows its list") { listedMore.stackRoutes.isEmpty && settled(listed.presenter.navigationHost) }
        XCTAssertFalse(listedTabs.isTabBarHidden, "the list shows the bar")
        XCTAssertNotNil(listedTabs.shownTabBar)
    }

    /// Only a route UIKit drops with a move of its tab is no Back: a pop of a stack whose root stays is one, followed as it is
    /// made, and so is a pop made before the move. A tab that moves twice in one change keeps its route, and one pushed in it.
    func testOnlyARouteDroppedWithItsTabsMoveIsNoBack() throws {
        let (session, tabs, _) = try moreFixture("more-change-stays")
        let navigation = session.presenter.navigationHost, controller = try XCTUnwrap(tabs as? TabController)
        let home = try XCTUnwrap(tabs.tabControllers?[0] as? UINavigationController), homeRoot = try XCTUnwrap(navigation.selectedKey)
        try tapNode(session, "open-detail")
        waitFor("Detail pushed in Home") { home.viewControllers.count == 2 && settled(navigation) }
        let back = try node(session, "back-detail").id
        navigation.whileTabsChange(controller) {
            home.popViewController(animated: false)
            home.view.layoutIfNeeded()
            XCTAssertEqual(navigation.selectedKey, homeRoot, "a pop of a stack that stays is followed as it is made")
        }
        waitFor("Exact settles") { settled(navigation) }
        XCTAssertEqual(journal(session, "press view \(back) (back)"), 1, "once")

        // Twice in one change, out of More and back
        let (twice, twiceTabs, _, full) = try fullUnderMore("more-change-twice")
        let twiceNavigation = twice.presenter.navigationHost, twiceController = try XCTUnwrap(twiceTabs as? TabController)
        let five = try XCTUnwrap(twiceTabs.tabControllers?[4] as? UINavigationController)
        try showAllTabs(twiceTabs)
        setSizeClasses(twiceTabs, horizontal: .compact)
        waitFor("Full in More") { twiceTabs.moreNavigationController.topViewController === full && settled(twiceNavigation) }
        twiceNavigation.whileTabsChange(twiceController) {
            setSizeClasses(twiceTabs, horizontal: .regular)
            setSizeClasses(twiceTabs, horizontal: .compact)
        }
        waitFor("Exact settles") { settled(twiceNavigation) }
        XCTAssertTrue(twiceTabs.moreNavigationController.topViewController === full, "Full is on top in More, as before")
        XCTAssertEqual(twiceNavigation.selectedKey, full.key, "and the router never left it")

        // Deeper, over Full, popped unheard within a change, and then the tab moves
        twice.presenter.press(try node(twice, "open-deeper").id)
        waitFor("Deeper over Full") { twiceTabs.moreNavigationController.stackRoutes.count == 3 && settled(twiceNavigation) }
        let deeperBack = try node(twice, "back-deeper").id, stack = twiceTabs.moreNavigationController, delegate = stack.delegate
        twiceNavigation.whileTabsChange(twiceController) {
            stack.delegate = nil
            stack.popViewController(animated: false)
            stack.delegate = delegate
            setSizeClasses(twiceTabs, horizontal: .regular)
        }
        waitFor("the router follows back to Full") { twiceNavigation.selectedKey == full.key && settled(twiceNavigation) }
        XCTAssertEqual(journal(twice, "press view \(deeperBack) (back)"), 1, "one Back")
        XCTAssertTrue(five.topViewController === full && five.viewControllers.count == 2, "Five's own controller shows Full over its root")

        // Full pushed within a change, and then the tab moves
        let (late, lateTabs, lateMore) = try moreFixture("more-change-late")
        let lateNavigation = late.presenter.navigationHost
        tapTab(lateTabs, of: lateMore)
        pickRow(lateTabs, 4)
        waitFor("the router follows Five, whose root More holds") { lateNavigation.routerTab == 4 && lateMore.stackRoutes.count == 1 && settled(lateNavigation) }
        let openFull = try node(late, "open-full").id, lateFive = try XCTUnwrap(lateTabs.tabControllers?[4] as? UINavigationController)
        lateNavigation.whileTabsChange(try XCTUnwrap(lateTabs as? TabController)) {
            late.presenter.press(openFull)
            lateTabs.view.layoutIfNeeded()
            XCTAssertEqual(lateMore.stackRoutes.count, 2, "Full is over Five's root in More")
            setSizeClasses(lateTabs, horizontal: .regular)
        }
        waitFor("Exact settles") { settled(lateNavigation) }
        XCTAssertEqual((lateFive.topViewController as? RouteController)?.key, lateNavigation.selectedKey, "Full is on top in Five's own controller")
        XCTAssertEqual(lateFive.viewControllers.count, 2)

        // A change within UIKit's own, while UIKit has Five's root between its stacks
        let (within, withinTabs, withinMore, top) = try fullUnderMore("more-change-within")
        let withinNavigation = within.presenter.navigationHost, withinController = try XCTUnwrap(withinTabs as? TabController)
        let root = try XCTUnwrap(withinMore.stackRoutes.first as? RouteController)
        let app = MoveHeard(), proxy = try XCTUnwrap(withinMore.delegate as? NavigationDelegateProxy)
        var between = false
        app.before = {
            guard !between, !root.inStack else { return }
            between = true
            withinNavigation.whileTabsChange(withinController) { XCTAssertFalse(withinNavigation.followPops(), "Full is no Back") }
        }
        proxy.give(app)
        defer { proxy.give(nil) }
        setSizeClasses(withinTabs, horizontal: .regular)
        waitFor("Exact settles") { settled(withinNavigation) }
        XCTAssertEqual(withinNavigation.selectedKey, top.key, "the router never left Full")
        XCTAssertTrue((withinTabs.tabControllers?[4] as? UINavigationController)?.topViewController === top)
        guard between else { throw XCTSkip("UIKit tells More's delegate of the pop after it has put the root back") }
    }

    /// A route UIKit drops with a move of its tab is written back once the change is over, with no animation, and again where
    /// UIKit declines that. UIKit's pop to More's list within a change drops Full as such a move does.
    func testARouteDroppedWithItsTabsMoveIsWrittenBack() throws {
        guard hostedWindowScene() != nil else { throw missing("scene", "on iOS 26.5 UIKit finishes an animated tab selection only in a connected scene's window") }
        let (session, tabs, more, full) = try fullUnderMore("more-change-declined")
        let five = try XCTUnwrap(tabs.tabControllers?[4] as? UINavigationController), navigation = session.presenter.navigationHost
        let controller = try XCTUnwrap(tabs as? TabController)
        // (Exact's writes, not UIKit's own of the routes it moves)
        var animated: [Bool] = [], within: [Int] = []
        UIView.setAnimationsEnabled(true)
        defer { UIView.setAnimationsEnabled(false) }
        try withNavigationStackWrites(shouldRefuse: { nav, routes in navigation.syncing && nav === five && routes.last === full && animated.count == 1 },
                                      observe: { nav, routes, wanted in
            guard navigation.syncing, nav === five, routes.last === full else { return }
            animated.append(wanted)
            within.append((tabs as? TabController)?.changes ?? 0)
        }, {
            navigation.whileTabsChange(controller) {
                more.popToRootViewController(animated: false)
                more.view.layoutIfNeeded()
            }
            waitFor("Full is over Five's root in its own controller") { five.topViewController === full && settled(navigation) }
        })
        XCTAssertEqual(navigation.selectedKey, full.key, "the router never left it")
        XCTAssertGreaterThan(animated.count, 1, "written again, once declined")
        XCTAssertEqual(animated.first, false)
        XCTAssertFalse(within.contains { $0 > 0 }, "none within UIKit's change")

        // UIKit's pop to More's list, which puts Five's root in its own controller alone (LLP 1075.003 §9.16), within a change
        // that a projection comes in, and one that leaves no other work to project
        for projects in [true, false] {
            let (session, tabs, more, full) = try fullUnderMore("more-change-list-\(projects)")
            let navigation = session.presenter.navigationHost, controller = try XCTUnwrap(tabs as? TabController)
            let five = try XCTUnwrap(tabs.tabControllers?[4] as? UINavigationController), root = try XCTUnwrap(more.stackRoutes.first)
            navigation.whileTabsChange(controller) {
                more.popToRootViewController(animated: false)
                more.view.layoutIfNeeded()
                XCTAssertTrue(five.viewControllers.elementsEqual([root], by: ===), "UIKit has put Five's root in its own controller")
                if projects { navigation.resync() }
                XCTAssertFalse(full.inStack, "no projection writes Full within the change")
                if !projects {
                    if controller.left.fit { session.presenter.owners.endViewChange() }
                    controller.left = LeftToTabsChange()
                }
            }
            XCTAssertTrue(full.inStack, "Full is back as the change ends")
            waitFor("Exact settles") { settled(navigation) }
            XCTAssertEqual(navigation.selectedKey, full.key, "the router never left it")
        }
    }

    private func settled(_ navigation: NavigationHost) -> Bool {
        !navigation.inTransition && !navigation.tabSelectionInFlight && !navigation.syncScheduled && navigation.restDifference == nil
    }

    /// Full, which hides the tab bar, over Five's root in More.
    private func fullUnderMore(_ label: String) throws -> (ExactSession, UITabBarController, UINavigationController, RouteController) {
        let (session, tabs, more) = try moreFixture(label)
        let navigation = session.presenter.navigationHost
        tapTab(tabs, of: more)
        pickRow(tabs, 4)
        waitFor("the router follows Five, whose root More holds") {
            navigation.routerTab == 4 && more.stackRoutes.count == 1 && more.transitionCoordinator == nil && !navigation.tabSelectionInFlight
        }
        try tapNode(session, "open-full")
        waitFor("Full pushed onto More") { more.stackRoutes.count == 2 && more.transitionCoordinator == nil && settled(navigation) }
        return (session, tabs, more, try XCTUnwrap(more.topViewController as? RouteController))
    }

    /// While UIKit changes its tabs, a transition's end leaves its fit and a projection its layout of the container to the
    /// end; the app's delegate, the rest of the projection and the routes' owner updates, sampled in UIKit's layout (LLP
    /// 1123, the insets model's rule 4), run as they come. A route's safe area is its owner update, not a cover.
    func testExactLaysOutItsTabContainerOnceUIKitHasChangedItsTabs() throws {
        final class Laid: UIView {
            var times = 0, laying = false, during: () -> Void = {}
            override func layoutSubviews() {
                super.layoutSubviews()
                times += 1
                laying = true
                during()
                laying = false
            }
        }
        let session = try fixture("more-change", wholeScreen: true)
        let presenter = session.presenter, navigation = presenter.navigationHost, tabs = try XCTUnwrap(navigation.tabController)
        let home = try XCTUnwrap(tabs.selectedViewController as? UINavigationController), root = try XCTUnwrap(home.topViewController as? RouteController)
        let app = MoveHeard(), proxy = try XCTUnwrap(home.delegate as? NavigationDelegateProxy)
        proxy.give(app)
        waitForMainQueue()
        let laid = Laid(), full = tabs.view.frame
        tabs.view.addSubview(laid)
        var times = 0, settled = full
        laid.during = { [weak navigation] in navigation?.reportCovers() }
        defer {
            proxy.give(nil)
            laid.removeFromSuperview()
        }
        let block = { presenter.owners.told[root.node.id]?.block }, whole = block(), page = presenter.viewport.frame
        let band = { presenter.owners.toldUpdates[root.node.id]?.band }
        for (fits, projects) in [(true, false), (false, true), (true, true)] {
            tabs.view.frame = CGRect(x: full.minX, y: full.minY, width: full.width, height: full.height - 100)
            let partway = tabs.view.frame, heard = app.times
            times = laid.times
            // A transition's fit restores the shortened viewport. A projection alone keeps the one-point offset, and lays out
            // the container at it.
            let placed = fits ? CGRect(x: page.minX, y: page.minY, width: page.width, height: page.height - 100) : page.offsetBy(dx: 0, dy: 1)
            presenter.viewport.frame = placed
            settled = fits ? full : full.offsetBy(dx: 0, dy: 1)
            navigation.whileTabsChange(try XCTUnwrap(tabs as? TabController)) {
                for each in [laid, tabs.view!] { each.setNeedsLayout() }
                root.additionalSafeAreaInsets.bottom = root.additionalSafeAreaInsets.bottom == 0 ? 20 : 0
                root.view.layoutIfNeeded()
                if projects {
                    navigation.projectionHeld = true
                    navigation.resync()
                    XCTAssertFalse(navigation.projectionHeld, "it projects at once")
                }
                if fits {
                    home.delegate?.navigationController?(home, didShow: root, animated: false)
                    XCTAssertEqual(app.times, heard + 1, "the app's delegate hears the call as it comes")
                    let told = block()
                    root.view.bounds.size.height -= 50
                    presenter.owners.publish()
                    XCTAssertEqual(block(), told, "a block waits for the fit, which tells it with the viewport")
                }
                XCTAssertEqual(presenter.viewport.frame, placed, "nothing fits the session within the change")
                XCTAssertEqual(tabs.view.frame, partway, "or sizes the container")
                XCTAssertEqual(laid.times, times, "or lays it out")
                XCTAssertTrue(navigation.coversAnswerOwed, "for which carried positions wait")
            }
            XCTAssertEqual(presenter.viewport.frame, fits ? page : placed, "the session is fitted where a transition ended")
            presenter.viewport.frame = page
            XCTAssertEqual(tabs.view.frame, settled)
            XCTAssertGreaterThan(laid.times, times)
            waitFor("the route's new safe area is told once the container is laid out") { band()?.bottom == root.view.safeAreaInsets.bottom }
            XCTAssertEqual(block(), whole, "and the routes' blocks")
            XCTAssertFalse(navigation.coversAnswerOwed)
        }
        root.additionalSafeAreaInsets.bottom = 0
        waitFor("UIKit and the router agree") { !navigation.inTransition && !navigation.syncScheduled && navigation.restDifference == nil }
    }

    /// A scroll made once the tabs' change ends, as a batch that answers the routes' owner updates makes it, is for the
    /// container as it is laid out (LLP 1123 D2). A view the app takes out of its window as it hears a move is not fitted.
    func testAScrollAfterTheTabsChangeIsForTheContainerAsLaidOut() throws {
        let session = try fixture("more-change-answer", wholeScreen: true)
        let presenter = session.presenter, navigation = presenter.navigationHost, view = try XCTUnwrap(session.view)
        let tabs = try XCTUnwrap(navigation.tabController as? TabController)
        let home = try XCTUnwrap(tabs.selectedViewController as? UINavigationController), root = try XCTUnwrap(home.topViewController)
        let app = MoveHeard(), proxy = try XCTUnwrap(home.delegate as? NavigationDelegateProxy)
        proxy.give(app)
        waitForMainQueue()
        let scroller = try XCTUnwrap(node(session, "list-home").scrollView)
        let middle = try XCTUnwrap(presenter.views.values.first { $0.props["id"] == "list-middle" })
        // How far the middle's end is from the port's
        let off = { scroller.convert(middle.bounds, from: middle).maxY - (scroller.bounds.maxY - scroller.adjustedContentInset.bottom) }
        tabs.view.frame.size.height -= 100
        XCTAssertGreaterThan(abs(off()), 1, "the middle's end is elsewhere to begin with")
        navigation.whileTabsChange(tabs) {
            home.delegate?.navigationController?(home, didShow: root, animated: false)
            root.additionalSafeAreaInsets.bottom = 20
            root.view.layoutIfNeeded()
        }
        presenter.scrollElementIntoView(["list-middle", "end", "nearest", "instant"])
        XCTAssertEqual(off(), 0, accuracy: 1, "the scroll is for the container as it is laid out")
        let size = session.rootSize
        app.hear = {
            view.removeFromSuperview()
            view.frame.size = CGSize(width: size.width - 100, height: size.height - 100)
        }
        navigation.whileTabsChange(tabs) { home.delegate?.navigationController?(home, didShow: root, animated: false) }
        XCTAssertEqual(session.rootSize, size)
        app.hear = {}
        proxy.give(nil)
        waitForMainQueue()
    }

    func testPendingTabEditorKeepsFocusWhenMovedBetweenBarAndMore() throws {
        let (session, tabs, more) = try moreFixture("more-pending-tab-editor")
        let p = session.presenter, navigation = p.navigationHost
        let controller = try XCTUnwrap(tabs as? TabController)
        let five = try XCTUnwrap(tabs.viewControllers?[4] as? UINavigationController)
        let pending = PendingTab(navigation: true)
        var vcs = try XCTUnwrap(tabs.viewControllers)
        vcs[4] = pending
        tabs.setViewControllers(vcs, animated: false)
        pending.install(five)
        navigation.tabStacks[navigation.tabPanels[4]] = pending
        tapTab(tabs, of: more)
        pickRow(tabs, 4)
        waitFor("Five is shown inside PendingTab") { navigation.routerTab == 4 && five.stackRoutes.count == 1 && settled(navigation) }
        try tapNode(session, "open-editor")
        waitFor("the editor is pushed in PendingTab's stack") { five.stackRoutes.count == 2 && settled(navigation) }
        let route = try XCTUnwrap(five.topViewController as? RouteController)
        let node = try node(session, "editor"), editor = try XCTUnwrap(node.textArea)
        XCTAssertTrue(navigation.tabStack(4) is PendingTab)
        XCTAssertEqual(navigation.selectedKey, route.key)
        XCTAssertTrue(editor.becomeFirstResponder())
        XCTAssertEqual(p.focusEvents.focused, node.id)

        // Move the editor's route from PendingTab's unwrapped stack into More: carryTabEditor
        // must unwrap PendingTab so the move arms carriedFocus and restores first responder.
        let moreRoot = more.viewControllers.first ?? UIViewController()
        let savedFive = five.stackRoutes
        var armed = false
        navigation.whileTabsChange(controller, sizeClassChange: true) {
            armed = p.carriedFocus != nil
            five.setViewControllers([], animated: false)
            more.setViewControllers([moreRoot] + savedFive, animated: false)
            _ = editor.resignFirstResponder()
        }
        XCTAssertTrue(armed, "carryTabEditor must unwrap PendingTab when moving into More")
        XCTAssertEqual(p.focusEvents.focused, node.id, "page focus stays held while moving into More")
        waitForMainQueue()
        XCTAssertTrue(editor.isFirstResponder, "editor regains first responder in More")
        XCTAssertEqual(p.focusEvents.focused, node.id)
        XCTAssertNil(p.carriedFocus)

        // Move the route back from More into PendingTab's unwrapped stack: carryTabEditor must
        // recognize the unwrapped destination stack and restore first responder again.
        armed = false
        navigation.whileTabsChange(controller, sizeClassChange: true) {
            armed = p.carriedFocus != nil
            more.setViewControllers([moreRoot, pending], animated: false)
            five.setViewControllers(savedFive, animated: false)
            _ = editor.resignFirstResponder()
        }
        XCTAssertTrue(armed, "carryTabEditor must unwrap PendingTab when returning from More")
        XCTAssertEqual(p.focusEvents.focused, node.id, "page focus stays held while returning from More")
        waitForMainQueue()
        XCTAssertTrue(editor.isFirstResponder, "editor regains first responder back in PendingTab")
        XCTAssertEqual(p.focusEvents.focused, node.id)
        XCTAssertNil(p.carriedFocus)
    }
}

/// An app's navigation delegate that hears `willShow` and `didShow`.
private final class MoveHeard: NSObject, UINavigationControllerDelegate {
    var times = 0, hear: () -> Void = {}, before: () -> Void = {}
    func navigationController(_ nav: UINavigationController, willShow controller: UIViewController, animated: Bool) { before() }
    func navigationController(_ nav: UINavigationController, didShow controller: UIViewController, animated: Bool) {
        times += 1
        hear()
    }
}
#endif
