#if os(iOS)
import UIKit
import XCTest
@testable import ExactKit
@testable import ExactNavigation

/// A header's search field as UIKit moves its bar into search (`HeaderSearch`).
extension NavigationBarIOSTests {
    /// An app's blur while UIKit still moves the bar into search: UIKit makes the field the first responder again as
    /// that move completes when editing ended during it, which would give the field its `focus` back unasked. The blur
    /// waits for the move to end (`HeaderSearch.resign`); the search, empty and put away, stays open as UIKit leaves
    /// it, and the field focuses again.
    func testABlurWhileTheBarMovesIntoSearchStays() throws {
        guard UIApplication.shared.connectedScenes.first is UIWindowScene else { throw missing("scene", "UIKit moves a bar into search in a transition only in a window a scene holds") }
        let session = try fixture("action-search", module: false)
        let nav = try XCTUnwrap(session.presenter.navigationHost.primaryNavigation)
        let search = try XCTUnwrap(nav.topViewController?.navigationItem.searchController)
        let barSearch = try XCTUnwrap((nav.topViewController as? RouteController)?.search)
        let source = try node(session, "header-search")
        source.props["id"] = "action-search"
        let field = search.searchBar.searchTextField
        session.presenter.focusElement(["action-search"])
        XCTAssertTrue(field.isFirstResponder)
        guard search.transitionCoordinator != nil else { throw XCTSkip("UIKit moved the bar into search at once: no transition to outlast") }
        session.presenter.blurElement(["action-search"])
        XCTAssertTrue(field.isFirstResponder, "the blur waits for the move into search")
        // The held blur runs as the move ends (`HeaderSearch.presented`), after UIKit's own refocus
        waitFor("the move into search and its transition end") { !barSearch.presenting && search.transitionCoordinator == nil }
        XCTAssertFalse(field.isFirstResponder, "UIKit's transition does not make the field the first responder again")
        XCTAssertTrue(search.isActive, "the empty search stays open")
        session.presenter.focusElement(["action-search"])
        XCTAssertTrue(field.isFirstResponder, "the field focuses again")
    }

    /// Pushing a bar-less route (`navigationBar="none"`) over an active header search hides the
    /// navigation bar for that route; popping back must restore the bar even though the returning
    /// route's search is still active (#2285).
    func testPoppingABarlessRouteOverActiveSearchRestoresTheNavigationBar() throws {
        guard UIApplication.shared.connectedScenes.first is UIWindowScene else { throw missing("scene", "a search controller presents only in a scene's window") }
        let session = try fixture("search-under-barless", module: false)
        let nav = try XCTUnwrap(session.presenter.navigationHost.primaryNavigation)
        let home = try XCTUnwrap(nav.topViewController as? RouteController)
        let search = try XCTUnwrap(home.navigationItem.searchController)
        search.isActive = true
        waitFor("the header search is active") { search.isActive && search.transitionCoordinator == nil }
        XCTAssertFalse(nav.isNavigationBarHidden, "active search leaves Exact's bar unhidden")
        XCTAssertTrue(session.navigate("/photo"))
        waitFor("the bar-less photo route is on top") {
            (nav.topViewController as? RouteController)?.node.props["testId"] == "route-photo" && nav.transitionCoordinator == nil
        }
        XCTAssertTrue(nav.isNavigationBarHidden, "the bar-less route hides the navigation bar")
        session.presenter.press(try node(session, "photo-back").id)
        waitFor("popped back to home") { nav.topViewController === home && nav.transitionCoordinator == nil }
        XCTAssertFalse(nav.isNavigationBarHidden, "returning to the route with active search restores the navigation bar")
        XCTAssertFalse(nav.navigationBar.isHidden, "the restored navigation bar is visible")
        XCTAssertTrue(search.isActive, "the search stayed active under the bar-less route")
        XCTAssertNotNil(search.searchBar.window, "the active search bar returns with the navigation bar")
        search.isActive = false
        waitFor("the search dismisses cleanly") { !search.isActive && search.transitionCoordinator == nil }
        XCTAssertFalse(nav.isNavigationBarHidden)
    }

    func testActionsFocusAndBlurTheProjectedSearchField() throws {
        let session = try fixture("action-search", module: false)
        let nav = try XCTUnwrap(session.presenter.navigationHost.primaryNavigation)
        let search = try XCTUnwrap(nav.topViewController?.navigationItem.searchController)
        let source = try node(session, "header-search")
        source.props["id"] = "action-search"
        session.presenter.focusElement(["action-search"])
        XCTAssertTrue(search.searchBar.searchTextField.isFirstResponder)
        session.presenter.blurElement(["action-search"])
        // In a scene's window UIKit moves the bar into search in a transition, and the blur waits for it (`HeaderSearch.resign`)
        until("the blur ends the field's editing") { !search.searchBar.searchTextField.isFirstResponder }
    }

    /// #3897: typing into a bar's search field starts UIKit's search presentation transition;
    /// `searchTransitioning` and `clock settle` wait for that transition to finish so an
    /// immediate `rebuild` succeeds on the first try without leaking a queued replacement.
    func testHeaderSearchPresentationSettlesBeforeRebuildAndRefusedRebuildQueuesNothing() throws {
        guard UIApplication.shared.connectedScenes.first is UIWindowScene else {
            throw missing("scene", "UIKit presents a search controller in a transition only in a scene window")
        }
        let session = try fixture("action-search", module: false)
        let nav = try XCTUnwrap(session.presenter.navigationHost.primaryNavigation)
        let route = try XCTUnwrap(nav.topViewController as? RouteController)
        let search = try XCTUnwrap(route.navigationItem.searchController)
        let barSearch = try XCTUnwrap(route.search)
        let input = try node(session, "header-search")
        let agent = Agent(session: session)

        // Start typing directly in the bar's search field, launching UIKit's search presentation.
        XCTAssertNil(agent.type(["id": Int(input.id), "text": "plank"])["error"])
        XCTAssertTrue(search.searchBar.searchTextField.isFirstResponder)

        // While the presentation transition is active, `searchTransitioning` and `hostsInTransition`
        // report it and a refused `rebuild()` must not enqueue a delayed replacement.
        if barSearch.presenting || search.transitionCoordinator != nil || route.transitionCoordinator != nil {
            XCTAssertTrue(session.presenter.navigationHost.searchTransitioning)
            XCTAssertTrue(agent.hostsInTransition)
            if session.app.replacements.interactionHold != nil {
                XCTAssertFalse(session.app.rebuild(), "rebuild refuses while UIKit's search transition holds")
                XCTAssertNil(session.app.replacements.reason, "refused rebuild must not leave a queued replacement")
            }
        }

        // `clock settle` waits until the search presentation transition ends so `rebuild()` succeeds at once.
        let settled = agent.clock(["settle": true])
        XCTAssertEqual(settled["settled"] as? Bool, true, "clock settle finishes after search presentation: \(settled)")
        XCTAssertFalse(barSearch.presenting)
        XCTAssertNil(search.transitionCoordinator)
        XCTAssertNil(route.transitionCoordinator)
        XCTAssertFalse(session.presenter.navigationHost.searchTransitioning)
        XCTAssertTrue(session.app.rebuild(), "rebuild succeeds on the first try once clock settle returns")
        XCTAssertNil(session.app.replacements.reason)
    }

    /// Removing a search root's inactive header search field in the action that pushes a route
    /// detaches `navigationItem.searchController` immediately while the root is covered.
    func testRemovingSearchFieldWhilePushingRouteDetachesSearchControllerWhileCovered() throws {
        let session = try fixture("search-detach-covered-inactive", module: false)
        let nav = try XCTUnwrap(session.presenter.navigationHost.primaryNavigation)
        let home = try XCTUnwrap(nav.topViewController as? RouteController)
        let search = try XCTUnwrap(home.navigationItem.searchController)
        XCTAssertFalse(search.isActive)
        let field = try node(session, "header-search")
        field.style["display"] = .string("none")
        XCTAssertTrue(session.navigate("/photo"))
        waitFor("photo is pushed over home") {
            (nav.topViewController as? RouteController)?.node.props["testId"] == "route-photo" && nav.transitionCoordinator == nil
        }
        XCTAssertNil(home.search, "covered root detaches Exact search once its header field is removed")
        XCTAssertNil(home.navigationItem.searchController, "covered root clears navigationItem.searchController while covered")
    }

    /// Removing an active header search field in the action that pushes a route completes
    /// UIKit's push and detaches `navigationItem.searchController` once the root is covered.
    func testRemovingActiveSearchFieldWhilePushingRouteCompletesPushAndDetaches() throws {
        guard UIApplication.shared.connectedScenes.first is UIWindowScene else {
            throw missing("scene", "a search controller presents only in a scene's window")
        }
        let session = try fixture("search-detach-covered-active", module: false)
        let nav = try XCTUnwrap(session.presenter.navigationHost.primaryNavigation)
        let home = try XCTUnwrap(nav.topViewController as? RouteController)
        let search = try XCTUnwrap(home.navigationItem.searchController)
        search.isActive = true
        waitFor("the header search is active") { search.isActive && search.transitionCoordinator == nil }
        let field = try node(session, "header-search")
        field.style["display"] = .string("none")
        XCTAssertTrue(session.navigate("/photo"))
        waitFor("photo stays pushed and covered root detaches search") {
            (nav.topViewController as? RouteController)?.node.props["testId"] == "route-photo"
                && nav.transitionCoordinator == nil
                && home.search == nil
                && home.navigationItem.searchController == nil
        }
        XCTAssertNil(home.search)
        XCTAssertNil(home.navigationItem.searchController)
    }

    /// A single stack's resting header search field (in UIKit's bottom bar on iOS 26+ as well as
    /// stacked under a title), or the button a bar collapses it into, joins to its authored `input` node
    /// and reports its `testId` in `tree --ax`.
    func testSingleStackSearchFieldJoinsToInputAndReportsTestIdInAxTree() throws {
        guard let scene = hostedWindowScene() else {
            throw missing("scene", "UIKit lays out a single stack's bottom-bar search only in a scene")
        }
        let plan = try fixturePlan("BAR_FIELD_DRAG")
        let session = ExactApp.shared.makeSession(label: "single-stack-search-ax")
        sessions.append(session)
        let view = ExactView(session: session), host = UIViewController()
        let window = UIWindow(windowScene: scene)
        window.rootViewController = host
        window.makeKeyAndVisible()
        self.window = window
        host.view.addSubview(view)
        XCTAssertNil(session.boot(plan: plan, size: window.bounds.size).error)
        view.frame = host.view.bounds
        view.layoutIfNeeded()
        let p = session.presenter
        waitFor("search attached to route") {
            (p.navigationHost.primaryNavigation?.topViewController as? RouteController)?.search != nil
        }
        let nav = try XCTUnwrap(p.navigationHost.primaryNavigation)
        let route = try XCTUnwrap(nav.topViewController as? RouteController)
        let search = try XCTUnwrap(route.search)
        let input = try XCTUnwrap(search.field)
        input.props["accessibilityLabel"] = "Search Chats"
        search.dress()

        func assertSearchJoined(_ label: String) throws {
            // UIKit shows the field, named by the input's label, or the button a bar collapses it into, as a folded
            // iPhone Duo's floating bar does. The case accepts the button wherever `collapsedSearch` finds one: it
            // checks the walk's join, and `SearchLevelsIOSTests` checks the lookup's choice. The lookup finds the
            // button once its glass has faded in and a touch reaches it, so each pass looks it up before it reads the
            // tree, whose walk joins by the same lookup.
            var elems: [[String: Any]] = [], button: UIView?
            let expected = {
                elems.first {
                    button == nil ? ($0["role"] as? String) == "textbox" && ($0["name"] as? String) == "Search Chats"
                        : ($0["role"] as? String) == "button" && ($0["name"] as? String) == button?.accessibilityLabel
                }
            }
            waitFor("\(label): the tree holds the search UIKit shows", facts: {
                "button \(String(describing: button)), elements \(elems.map { "\($0["role"] ?? "") \($0["name"] ?? "")" })"
            }) {
                button = p.navigationHost.collapsedSearch(input)?.view
                elems = (p.axElements(roots: p.accessibilitySurfaces)["elements"] as? [[String: Any]]) ?? []
                return expected() != nil
            }
            let fieldElem = try XCTUnwrap(expected(), "\(label): missing the search's \(button == nil ? "Search Chats textbox" : "button") in \(elems)")
            XCTAssertEqual(fieldElem["id"] as? UInt32, input.id, "\(label): joins to input #\(input.id), not root: \(fieldElem)")
            XCTAssertEqual(fieldElem["via"] as? String, "owner", "\(label): joined by owner: \(fieldElem)")
            XCTAssertEqual(fieldElem["testId"] as? String, "search", "\(label): reports authored testId: \(fieldElem)")
        }

        // Resting bottom-bar (integrated) placement on iOS 26+.
        try assertSearchJoined("bottom-bar")

        // Stacked under title placement too.
        route.navigationItem.preferredSearchBarPlacement = .stacked
        nav.view.layoutIfNeeded()
        try assertSearchJoined("stacked")

        // Also verify `native.identifier` reads a UIView's accessibilityIdentifier when it differs from testId, where the
        // field shows: a folded iPhone Duo's bar shows the button in both of the case's phases
        guard p.navigationHost.collapsedSearch(input) == nil else { return }
        search.bindEditor().accessibilityIdentifier = "custom-hatch-search-id"
        let ax = p.axElements(roots: p.accessibilitySurfaces)
        let elems = (ax["elements"] as? [[String: Any]]) ?? []
        let fieldElem = try XCTUnwrap(elems.first { ($0["id"] as? UInt32) == input.id })
        XCTAssertEqual((fieldElem["native"] as? [String: Any])?["identifier"] as? String, "custom-hatch-search-id")
    }
}
#endif
