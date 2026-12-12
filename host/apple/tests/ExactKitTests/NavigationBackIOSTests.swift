#if os(iOS)
import UIKit
import XCTest
@testable import ExactKit
@testable import ExactNavigation

/// Tests for UIKit navigation-bar Back projection (`UINavigationItem.backAction`, the font the named
/// control writes) and agent Back button aiming across inline-title shifts and mixed `appearance: none` headers.
final class NavigationBackIOSTests: XCTestCase {
    private var window: UIWindow?
    private var session: ExactSession?

    override func tearDown() {
        endCurrentSession()
        UIView.setAnimationsEnabled(true)
        super.tearDown()
    }

    private func until(_ what: String, _ seconds: Double = 8, file: StaticString = #filePath, line: UInt = #line, _ done: () -> Bool) {
        let deadline = Date().addingTimeInterval(seconds)
        while !done(), Date() < deadline { RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.01)) }
        XCTAssertTrue(done(), what, file: file, line: line)
    }

    private func node(_ testId: String) -> NodeView? {
        session?.presenter.views.values.first { $0.props["testId"] == testId }
    }

    private func stateInt(_ session: ExactSession, _ name: String) -> Int? {
        guard let data = session.agent("{\"op\":\"state\"}").data(using: .utf8),
              let json = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
              let values = json["slots"] as? [String: Any] else { return nil }
        return values[name] as? Int
    }

    private func boot(_ fixture: String, in scene: UIWindowScene, compact: Bool = false, natives: (any NativeModuleHosting)? = nil) throws -> ExactSession {
        let plan = try fixturePlan(fixture)
        let previousMake = NativeModuleLink.make
        defer { NativeModuleLink.make = previousMake }
        if let natives { NativeModuleLink.make = { natives } }
        let session = ExactApp.shared.makeSession(label: fixture)
        self.session = session
        let view = ExactView(session: session)
        let host = UIViewController()
        let window = UIWindow(windowScene: scene)
        window.frame = compact ? CGRect(x: 0, y: 0, width: 402, height: 874) : CGRect(x: 0, y: 0, width: 393, height: 852)
        if compact { window.traitOverrides.horizontalSizeClass = .compact }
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

    private func fixture(_ scene: UIWindowScene, natives: (any NativeModuleHosting)? = nil) throws -> (ExactSession, UITabBarController, UINavigationController) {
        let session = try boot("NAV_BACK_GUARD", in: scene, natives: natives)
        let tabs = try XCTUnwrap(session.presenter.navigationHost.tabController)
        session.presenter.press(try XCTUnwrap(node("tab-sessions")).id)
        until("sessions tab selected") { tabs.selectedIndex == 1 && session.presenter.navigationHost.primaryNavigation != nil }
        let nav = try XCTUnwrap(tabs.selectedViewController as? UINavigationController)
        until("sessions root settled") {
            nav.viewControllers.count == 1 && nav.transitionCoordinator == nil && !session.presenter.navigationHost.transitioning
                && nav.topViewController?.viewIfLoaded?.window != nil
        }
        return (session, tabs, nav)
    }

    private func pushRoute(_ testId: String, in nav: UINavigationController) throws {
        let session = try XCTUnwrap(self.session)
        let button = try XCTUnwrap(node(testId))
        session.presenter.press(button.id)
        until("\(testId) pushed and settled") {
            nav.viewControllers.count == 2 && nav.transitionCoordinator == nil && !session.presenter.navigationHost.transitioning
                && nav.topViewController?.viewIfLoaded?.window != nil
        }
        window?.layoutIfNeeded()
    }

    /// Presses UIKit's rendered navigation-bar Back control (`drawnBackControl`) through
    /// UIKit's real control dispatch so both `backAction` and any native pop behavior run.
    private func pressRenderedBackControl(on nav: UINavigationController, file: StaticString = #filePath, line: UInt = #line) throws {
        nav.navigationBar.layoutIfNeeded()
        let control = try XCTUnwrap(nav.navigationBar.drawnBackControl(), "navigation bar must render a Back control", file: file, line: line)
        let events: UIControl.Event = control.allControlEvents.contains(.primaryActionTriggered) ? .primaryActionTriggered : .touchUpInside
        control.sendActions(for: events)
    }

    func testBackActionRefusingWithConfirmationKeepsControllerAndOpensAlert() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "navigation bar back button and confirmation dialogs require a hosted window scene") }
        let (session, _, nav) = try fixture(scene)
        try pushRoute("open-detail", in: nav)
        let detail = try XCTUnwrap(nav.topViewController)
        let home = nav.viewControllers[0]
        XCTAssertEqual(home.navigationItem.backButtonDisplayMode, .minimal)
        XCTAssertNil(home.navigationItem.backButtonTitle)
        XCTAssertNotNil(detail.navigationItem.backAction, "pushed route must own backAction")

        try pressRenderedBackControl(on: nav)
        until("confirmation dialog presented without popping") {
            self.stateInt(session, "leaves") == 1 && session.presenter.menus.confirmation != nil
        }
        XCTAssertEqual(nav.viewControllers.count, 2, "UIKit must not pop while handler refuses")
        XCTAssertIdentical(nav.topViewController, detail, "same pushed controller stays mounted")
        // If a transition coordinator is active, it belongs to presenting the confirmation alert, never popping detail -> home.
        if let tc = nav.transitionCoordinator {
            XCTAssertFalse(tc.viewController(forKey: .from) === detail && tc.viewController(forKey: .to) === home,
                           "no pop transition should have started")
        }
        until("alert presentation settled without popping") { nav.transitionCoordinator == nil }
        XCTAssertEqual(nav.viewControllers.count, 2)
        XCTAssertIdentical(nav.topViewController, detail)

        // Choosing Stay closes the dialog while keeping the pushed route mounted.
        session.presenter.press(try XCTUnwrap(node("cancel-leave")).id)
        until("stay closes alert while keeping detail mounted") {
            session.presenter.menus.confirmation == nil && nav.transitionCoordinator == nil
        }
        XCTAssertEqual(nav.viewControllers.count, 2)
        XCTAssertIdentical(nav.topViewController, detail)
        XCTAssertEqual(stateInt(session, "leaves"), 1)

        // Pressing Back again and confirming Leave pops once to root.
        try pressRenderedBackControl(on: nav)
        until("second confirmation dialog presented") {
            self.stateInt(session, "leaves") == 2 && session.presenter.menus.confirmation != nil
        }
        session.presenter.press(try XCTUnwrap(node("confirm-leave")).id)
        until("confirmed leave pops to root") {
            nav.viewControllers.count == 1 && nav.transitionCoordinator == nil && session.presenter.menus.confirmation == nil
        }
        XCTAssertEqual(stateInt(session, "leaves"), 2, "confirming must not invoke leaveSession twice")
    }

    func testBackActionRedirectingToAnotherTabSwitchesCleanlyOnce() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "navigation bar back button requires a hosted window scene") }
        let (session, tabs, nav) = try fixture(scene)
        session.presenter.press(try XCTUnwrap(node("mode-redirect")).id)
        try pushRoute("open-detail", in: nav)
        let detail = try XCTUnwrap(nav.topViewController)

        try pressRenderedBackControl(on: nav)
        until("redirected to agents tab") {
            tabs.selectedIndex == 0 && self.stateInt(session, "leaves") == 1 && !session.presenter.navigationHost.transitioning
        }
        XCTAssertEqual(stateInt(session, "leaves"), 1, "leaveSession runs exactly once")
        XCTAssertEqual(tabs.selectedIndex, 0)
        XCTAssertEqual(nav.viewControllers.count, 2, "source tab stack stays intact after redirect")
        XCTAssertIdentical(nav.topViewController, detail)
    }

    func testBackActionNormalPopPressesOnceAndPreservesTitledAppearance() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "navigation bar back button requires a hosted window scene") }
        let (session, _, nav) = try fixture(scene)
        session.presenter.press(try XCTUnwrap(node("mode-pop")).id)
        session.presenter.press(try XCTUnwrap(node("toggle-titled")).id)
        try pushRoute("open-detail", in: nav)
        let home = nav.viewControllers[0]
        XCTAssertEqual(home.navigationItem.backButtonDisplayMode, .default)
        XCTAssertEqual(home.navigationItem.backButtonTitle, "Agents")

        try pressRenderedBackControl(on: nav)
        until("normal pop completes") {
            nav.viewControllers.count == 1 && nav.transitionCoordinator == nil && !session.presenter.navigationHost.transitioning
        }
        XCTAssertEqual(stateInt(session, "leaves"), 1, "followPops must not fire a second press")
        XCTAssertNil(home.navigationItem.backAction, "root item must never keep a backAction")
    }

    func testBackActionWithoutAuthoredControlRoutesThroughRootNavigateBeforePop() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "navigation bar back button requires a hosted window scene") }
        let (session, _, nav) = try fixture(scene)
        try pushRoute("open-plain", in: nav)
        let plain = try XCTUnwrap(nav.topViewController)

        try pressRenderedBackControl(on: nav)
        until("root navigate invoked and confirmation shown") {
            self.stateInt(session, "navigated") == 1 && session.presenter.menus.confirmation != nil
        }
        XCTAssertEqual(nav.viewControllers.count, 2)
        XCTAssertIdentical(nav.topViewController, plain)
    }

    func testRouteHatchBackActionIsNotClobberedByReprojection() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "navigation bar back button requires a hosted window scene") }
        let (session, _, nav) = try fixture(scene)
        try pushRoute("open-detail", in: nav)
        let detail = try XCTUnwrap(nav.topViewController)
        let hatchID = UIAction.Identifier("app.custom.hatch.back")
        detail.navigationItem.backAction = UIAction(title: "Custom", identifier: hatchID) { _ in }

        // Force a re-projection pass (toggling Back title mutates `barSource`).
        session.presenter.press(try XCTUnwrap(node("detail-toggle-titled")).id)
        until("reprojection completes") { nav.viewControllers[0].navigationItem.backButtonTitle == "Agents" }
        XCTAssertEqual(detail.navigationItem.backAction?.identifier, hatchID, "hatch-owned backAction must survive reprojection")
    }

    func testAgentTapOnBackButtonSucceedsWithTwoTrailingButtonsShiftingInlineTitle() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "navigation bar layout requires a hosted window scene") }
        let (session, _, nav) = try fixture(scene)
        try pushRoute("open-detail", in: nav)
        let bar = nav.navigationBar
        let agent = Agent(session: session)
        let back = try XCTUnwrap(node("back-detail"))

        if !bar.traitCollection.placesVerticalBar {
            let control = try XCTUnwrap(bar.drawnBackControl(), "drawnBackControl must locate Back")
            XCTAssertGreaterThanOrEqual(control.convert(control.bounds, to: bar).width, 20)
            let fallback = try XCTUnwrap(bar.drawnBackControlPublicFallback(), "public-API fallback must ignore the left-shifted inline title control")
            XCTAssertIdentical(fallback, control)
            let crowd = UIView(frame: bar.bounds)
            for _ in 0...TitleLookupLimit.limit { crowd.addSubview(UIView()) }
            bar.insertSubview(crowd, at: 0)
            defer { crowd.removeFromSuperview() }
            let itemTitle = try XCTUnwrap(nav.topViewController?.navigationItem.title)
            XCTAssertNil(try? bar.drawnTitleLabel(itemTitle)?.get(), "precondition: whole-bar title lookup hits its bound")
            let crowdedFallback = try XCTUnwrap(bar.drawnBackControlPublicFallback(), "public-API fallback must still ignore the shifted inline title in a crowded bar")
            XCTAssertIdentical(crowdedFallback, control)
            crowd.removeFromSuperview()
            // Crowding inside the shifted inline title control itself must not classify it as a second Back candidate.
            let titleLabel = try XCTUnwrap(bar.drawnTitleLabel(itemTitle)?.get())
            let titleControl = try XCTUnwrap(sequence(first: titleLabel as UIView, next: \.superview)
                .prefix(while: { $0 !== bar }).first(where: { $0 is UIControl }) as? UIControl)
            let innerCrowd = UIView(frame: titleControl.bounds)
            for _ in 0...TitleLookupLimit.limit { innerCrowd.addSubview(UIView()) }
            titleControl.addSubview(innerCrowd)
            defer { innerCrowd.removeFromSuperview() }
            let crowdedTitleFallback = try XCTUnwrap(bar.drawnBackControlPublicFallback(), "public-API fallback must prefer the positively identified Back button over an indeterminate title control")
            XCTAssertIdentical(crowdedTitleFallback, control)
            control.isHidden = true
            XCTAssertNil(bar.drawnBackControlPublicFallback(), "an indeterminate title control alone must not be returned as Back")
            control.isHidden = false
            innerCrowd.removeFromSuperview()
        }
        let reply = agent.tap(["id": Int(back.id)])
        XCTAssertNil(reply["error"], "agent tap on back must succeed: \(reply)")
        XCTAssertEqual(reply["pressed"] as? Int, Int(back.id))
        until("agent tap ran leaveSession") {
            self.stateInt(session, "leaves") == 1 && session.presenter.menus.confirmation != nil
        }
    }

    func testAgentTapOnBackButtonSucceedsWithAppearanceNoneSibling() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "navigation bar layout requires a hosted window scene") }
        let (session, _, nav) = try fixture(scene)
        try pushRoute("open-mixed", in: nav)
        let agent = Agent(session: session)
        let back = try XCTUnwrap(node("back-mixed"))

        let reply = agent.tap(["id": Int(back.id)])
        XCTAssertNil(reply["error"], "agent tap on mixed header back must succeed: \(reply)")
        XCTAssertEqual(reply["pressed"] as? Int, Int(back.id))
        until("mixed back tap ran leaveSession") {
            self.stateInt(session, "leaves") == 1
        }
    }

    private func drawnBackFont(_ title: String, in bar: UINavigationBar) -> UIFont? {
        func find(in view: UIView) -> UIFont? {
            guard !view.isHidden, view.alpha > 0 else { return nil }
            if let label = view as? UILabel, label.text == title, !label.bounds.isEmpty, bar.bounds.intersects(label.convert(label.bounds, to: bar)) {
                return label.font
            }
            return view.subviews.lazy.compactMap { find(in: $0) }.first
        }
        bar.layoutIfNeeded()
        return find(in: bar)
    }

    private func appearances(_ item: UINavigationItem) -> [UINavigationBarAppearance?] {
        [item.standardAppearance, item.compactAppearance, item.scrollEdgeAppearance, item.compactScrollEdgeAppearance]
    }

    /// Back's title font in every state of each of `appearances`, and the one UIKit draws.
    private func assertBackFonts(in appearances: [UINavigationBarAppearance?], drawn: UIFont?, size: CGFloat, weight: Int? = nil, family: String? = nil,
                                 file: StaticString = #filePath, line: UInt = #line) throws {
        var fonts = [("drawn", try XCTUnwrap(drawn, "UIKit draws the Back title", file: file, line: line))]
        for (slot, appearance) in appearances.enumerated() {
            let back = try XCTUnwrap(appearance, "appearance \(slot)", file: file, line: line).backButtonAppearance
            for (state, attributes) in [("normal", back.normal), ("highlighted", back.highlighted), ("disabled", back.disabled), ("focused", back.focused)] {
                let what = "appearance \(slot), \(state)"
                fonts.append((what, try XCTUnwrap(attributes.titleTextAttributes[.font] as? UIFont, what, file: file, line: line)))
            }
        }
        for (what, font) in fonts {
            XCTAssertEqual(font.pointSize, size, what, file: file, line: line)
            if let weight { XCTAssertEqual(TextEngine.controlWeight(font), weight, what, file: file, line: line) }
            if let family { XCTAssertEqual(font.familyName, family, what, file: file, line: line) }
        }
    }

    /// Back's title on a route with no header family, as its control's size is written, changed in place and
    /// taken away: `drawn` reads the font UIKit draws it in. Returns UIKit's own font.
    private func walkBackSizes(of item: UINavigationItem, drawn: () -> UIFont?) throws -> UIFont {
        until("UIKit draws Back's title") { drawn() != nil }
        let stock = try XCTUnwrap(drawn())
        XCTAssertTrue(appearances(item).allSatisfy { $0 == nil })

        try press("size-28")
        until("UIKit draws the 28 pt Back title") { drawn()?.pointSize == 28 }
        try assertBackFonts(in: appearances(item), drawn: drawn(), size: 28, weight: 700)
        let sized = try XCTUnwrap(node("back"))

        try press("size-22")
        until("UIKit draws the 22 pt Back title") { drawn()?.pointSize == 22 }
        XCTAssertIdentical(node("back"), sized, "the size changed on the control in place")
        try assertBackFonts(in: appearances(item), drawn: drawn(), size: 22, weight: 700)

        try press("size-unsaid")
        until("UIKit draws its own Back title again") { drawn() == stock }
        XCTAssertTrue(appearances(item).allSatisfy { $0 == nil }, "an unsaid font leaves the item's appearances alone")
        return stock
    }

    private func press(_ testId: String) throws { session?.presenter.press(try XCTUnwrap(node(testId)).id) }

    /// LLP 1115, "what the author writes wins", and LLP 1069.011.001 D4: the size and weight written on the stack's
    /// named Back control are UIKit's Back title's, in the header's family where it writes one (LLP 1141.004 D1).
    func testANamedBackControlsWrittenFontIsUIKitsBackTitles() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "UIKit draws the bar's Back title in a hosted window scene") }
        let session = try boot("BACK_FONT", in: scene)
        until("home shown") { session.presenter.navigationHost.primaryNavigation?.topViewController?.viewIfLoaded?.window != nil }
        let nav = try XCTUnwrap(session.presenter.navigationHost.primaryNavigation)
        func drawn() -> UIFont? { drawnBackFont("Shelf", in: nav.navigationBar) }
        func home() throws {
            try pressRenderedBackControl(on: nav)
            until("home is visible again") {
                nav.viewControllers.count == 1 && nav.transitionCoordinator == nil && !session.presenter.navigationHost.transitioning
            }
        }
        try pushRoute("open-detail", in: nav)
        let stock = try walkBackSizes(of: try XCTUnwrap(nav.topViewController).navigationItem, drawn: drawn)

        try home()
        try pushRoute("open-branded", in: nav)
        let branded = try XCTUnwrap(nav.topViewController?.navigationItem)
        until("UIKit draws Back's title in the header's family") { drawn()?.familyName == "Georgia" }
        // A family alone brands the appearances the bar has; a written size makes all four the item's own.
        let inherited = appearances(branded).map { $0 == nil }
        XCTAssertEqual(inherited.first, false)
        try assertBackFonts(in: appearances(branded).filter { $0 != nil }, drawn: drawn(), size: stock.pointSize, family: "Georgia")

        try press("size-28")
        until("UIKit draws the 28 pt Back title in the family") { drawn()?.pointSize == 28 }
        try assertBackFonts(in: appearances(branded), drawn: drawn(), size: 28, family: "Georgia")
        let window = try XCTUnwrap(self.window)
        func titleSize() -> CGFloat? { (branded.standardAppearance?.titleTextAttributes[.font] as? UIFont)?.pointSize }
        window.traitOverrides.preferredContentSizeCategory = .accessibilityExtraExtraExtraLarge
        until("Dynamic Type scales the header's family to UIKit's inline limit, and Back keeps its size") { titleSize() == 21 && drawn()?.pointSize == 28 }
        try assertBackFonts(in: appearances(branded), drawn: drawn(), size: 28, family: "Georgia")
        window.traitOverrides.preferredContentSizeCategory = .large
        until("the header's family returns to the default size") { titleSize() == 17 && drawn()?.pointSize == 28 }

        try press("size-unsaid")
        until("UIKit draws the family at its own Back size again") { drawn()?.pointSize == stock.pointSize }
        XCTAssertEqual(appearances(branded).map { $0 == nil }, inherited, "the appearances the size made the item's own are the bar's again")
        try assertBackFonts(in: appearances(branded).filter { $0 != nil }, drawn: drawn(), size: stock.pointSize, family: "Georgia")

        try home()
        try pushRoute("open-sized", in: nav)
        until("a size written before the push is Back's title's as the route arrives") { drawn()?.pointSize == 28 }
        try assertBackFonts(in: appearances(try XCTUnwrap(nav.topViewController).navigationItem), drawn: drawn(), size: 28, weight: 700)

        try home()
        try pushRoute("open-weighted", in: nav)
        let weighted = try XCTUnwrap(nav.topViewController).navigationItem
        until("a weight alone keeps UIKit's Back size") { drawn().map(TextEngine.controlWeight) == 700 }
        try assertBackFonts(in: appearances(weighted), drawn: drawn(), size: stock.pointSize, weight: 700)
        window.traitOverrides.preferredContentSizeCategory = .accessibilityExtraExtraExtraLarge
        until("and takes UIKit's size for a text size that changes while the route shows") { drawn()?.pointSize == 21 }
        try assertBackFonts(in: appearances(weighted), drawn: drawn(), size: 21, weight: 700)
    }

    /// A collapsed split's list bar shows the detail column's first route, with its Back.
    func testANamedBackControlsWrittenFontIsUIKitsBackTitlesInACollapsedSplit() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "UIKit draws the bar's Back title in a hosted window scene") }
        let session = try boot("BACK_FONT_SPLIT", in: scene, compact: true)
        let navHost = session.presenter.navigationHost
        until("collapsed split installed") { navHost.split?.controller.isCollapsed == true && !navHost.transitioning }
        let columns = try XCTUnwrap(navHost.split)
        try press("open-detail")
        until("detail pushed in collapsed split") {
            columns.detailRoutes.count == 1 && columns.nested && columns.list.transitionCoordinator == nil
                && columns.detail.transitionCoordinator == nil && !navHost.transitioning
        }
        _ = try walkBackSizes(of: try XCTUnwrap(columns.detailRoutes.first).navigationItem) { drawnBackFont("Shelf", in: columns.list.navigationBar) }
    }

    func testCollapsedSplitDetailBackRunsNavigationBackWithoutDisturbingBarItems() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "collapsed split bar requires a hosted window scene") }
        let session = try boot("SPLIT_BACK_GUARD", in: scene, compact: true)

        let navHost = session.presenter.navigationHost
        until("collapsed split installed") {
            navHost.split != nil && navHost.split?.controller.isCollapsed == true && !navHost.transitioning
        }
        let columns = try XCTUnwrap(navHost.split)
        let listRoot = try XCTUnwrap(columns.list.stackRoutes.first as? RouteController)
        // A vertical bar's Back is named only by `backButtonTitle`, so there the host fills it from the route's heading (`BackHistory`)
        let unauthored: String? = columns.list.traitCollection.placesVerticalBar ? "Library" : nil
        XCTAssertEqual(listRoot.navigationItem.backButtonTitle, unauthored, "empty detail stack leaves list root Back default")

        session.presenter.press(try XCTUnwrap(node("open-split-detail")).id)
        until("detail pushed in collapsed split") {
            columns.detailRoutes.count == 1 && columns.nested && columns.list.transitionCoordinator == nil
                && columns.detail.transitionCoordinator == nil && !navHost.transitioning
        }
        window?.layoutIfNeeded()

        let detail = try XCTUnwrap(columns.detailRoutes.first)
        XCTAssertEqual(listRoot.navigationItem.backButtonDisplayMode, .default)
        XCTAssertEqual(listRoot.navigationItem.backButtonTitle, "Shelves")
        XCTAssertEqual(detail.navigationItem.backAction?.identifier, NavigationHost.exactBackActionID)
        XCTAssertEqual(detail.navigationItem.leftBarButtonItems?.count, 1, "detail leading item stays intact")
        XCTAssertEqual(detail.navigationItem.rightBarButtonItems?.count, 1, "detail trailing item stays intact")
        XCTAssertTrue(detail.navigationItem.leftItemsSupplementBackButton)
        let backControl = try XCTUnwrap(columns.list.navigationBar.drawnBackControl(), "collapsed split list bar must show one Back control")
        XCTAssertGreaterThanOrEqual(backControl.convert(backControl.bounds, to: columns.list.navigationBar).width, 20)

        // Pressing UIKit's rendered Back control runs leaveSession without popping the detail column.
        try pressRenderedBackControl(on: columns.list)
        until("collapsed split confirmation dialog opened without popping") {
            self.stateInt(session, "leaves") == 1 && session.presenter.menus.confirmation != nil
        }
        XCTAssertEqual(columns.detailRoutes.count, 1)
        XCTAssertTrue(columns.nested)
        XCTAssertIdentical(columns.detailRoutes.first, detail)
        XCTAssertEqual(detail.navigationItem.leftBarButtonItems?.count, 1)
        XCTAssertEqual(detail.navigationItem.rightBarButtonItems?.count, 1)

        // Confirming Leave pops detail cleanly, takes the detail's Back title off the list root and clears detail's backAction.
        session.presenter.press(try XCTUnwrap(node("confirm-leave")).id)
        until("collapsed split detail popped and list root Back cleared") {
            columns.shown.count == 1 && !columns.nested && !columns.showsDetail && session.presenter.menus.confirmation == nil
                && columns.list.transitionCoordinator == nil && !navHost.transitioning
                && detail.navigationItem.backAction == nil
        }
        XCTAssertEqual(stateInt(session, "leaves"), 1, "confirmed split leave must not double-invoke leaveSession")
        XCTAssertEqual(listRoot.navigationItem.backButtonDisplayMode, .default)
        XCTAssertEqual(listRoot.navigationItem.backButtonTitle, unauthored, "clearing detail stack must reset list root Back title")
        XCTAssertNil(detail.navigationItem.backAction, "popped detail must clear Exact's backAction once unnested")
    }

    /// Issue #3610: on an unnamed root (`navigationBack=""`), a pushed route's header button whose
    /// `id` computes to `""` stays an ordinary bar item, never sets UIKit's Back title, and is hit
    /// as its own item while the separate system Back returns home.
    func testEmptyIDHeaderButtonStaysOrdinaryBarItemAndSystemBackReturnsHome() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "navigation bar projection requires a hosted window scene") }
        let session = try boot("EMPTY_ID_BACK", in: scene)
        until("home shown") { session.presenter.navigationHost.primaryNavigation?.topViewController?.viewIfLoaded?.window != nil }
        let nav = try XCTUnwrap(session.presenter.navigationHost.primaryNavigation)
        let home = try XCTUnwrap(nav.topViewController as? RouteController)
        try pushRoute("open-detail", in: nav)
        let detail = try XCTUnwrap(nav.topViewController as? RouteController)
        let photo = try XCTUnwrap(node("photo"))
        let navHost = session.presenter.navigationHost

        // Header projection, Back title, list-row dependencies and hit testing all treat `""` as unnamed.
        XCTAssertEqual(detail.navigationItem.rightBarButtonItems?.count, 1, "Photo stays an ordinary bar item")
        XCTAssertFalse(detail.navigationItem.hidesBackButton, "system Back stays shown")
        XCTAssertNil(navHost.namedBackControl(in: detail), "empty navigationBack names no Back title source")
        let unauthored: String? = nav.traitCollection.placesVerticalBar ? "Home" : nil
        XCTAssertEqual(home.navigationItem.backButtonTitle, unauthored, "Back title does not come from Photo")
        XCTAssertNil(navHost.backButtonBar(photo), "Photo is not aimed as UIKit's Back button")
        XCTAssertNotNil(navHost.barButtonItem(photo), "Photo resolves to its own bar button item")
        XCTAssertNil(ListRowDependencies(session.presenter, routeTargets: []).back)
        XCTAssertFalse(try XCTUnwrap(HeaderShape.bar(of: detail.node, back: "", backIsUIKits: true)).authoredBack)

        // Tapping Photo through the agent hits its own bar item and increments `zooms` without popping.
        let reply = Agent(session: session).tap(["id": Int(photo.id)])
        XCTAssertNil(reply["error"], "tapping Photo in the header must succeed: \(reply)")
        until("Photo incremented zooms while staying on detail") { self.stateInt(session, "zooms") == 1 }
        XCTAssertEqual(nav.viewControllers.count, 2)

        // Even with appearance="none", an empty-id header button is never the authored Back control.
        session.presenter.apply(wireBatch([["op": "style", "id": Int(photo.id), "style": ["appearance": "none", "written": ["appearance"]]]]))
        XCTAssertFalse(try XCTUnwrap(HeaderShape.bar(of: detail.node, back: "", backIsUIKits: true)).authoredBack)
        XCTAssertFalse(detail.navigationItem.hidesBackButton, "system Back stays shown beside an appearance=none empty-id button")
        session.presenter.apply(wireBatch([["op": "style", "id": Int(photo.id), "style": ["appearance": "auto", "written": ["appearance"]]]]))

        // Pressing UIKit's rendered Back control returns home without invoking Photo.
        try pressRenderedBackControl(on: nav)
        until("system Back returns home") {
            nav.viewControllers.count == 1 && nav.transitionCoordinator == nil && !navHost.transitioning
        }
        XCTAssertEqual(stateInt(session, "zooms"), 1, "system Back must not invoke Photo")
    }

    private func hasVisibleLeadingControl(in bar: UINavigationBar, item: UINavigationItem) -> Bool {
        let excluded = Set(((item.leftBarButtonItems ?? []) + (item.rightBarButtonItems ?? [])).compactMap(\.customView))
        let titleControl: UIControl? = item.title.flatMap { try? bar.drawnTitleLabel($0)?.get() }.flatMap { label in
            sequence(first: label as UIView, next: \.superview)
                .prefix { $0 !== bar }
                .first { $0 is UIControl } as? UIControl
        }
        var pending = bar.subviews
        while let view = pending.popLast() {
            guard !view.isHidden, view.alpha > 0.01, view !== item.titleView, view !== titleControl, !excluded.contains(view) else { continue }
            if let control = view as? UIControl, control.isUserInteractionEnabled {
                let frame = control.convert(control.bounds, to: bar)
                if !frame.isEmpty, frame.midX < bar.bounds.width * 0.35 { return true }
                continue
            }
            pending += view.subviews
        }
        return false
    }

    func testRouteHatchClearedBackActionAndHiddenBackSurviveReprojection() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "navigation bar back button requires a hosted window scene") }
        let stub = RouteHatchBackStub()
        var detailHatchEvents: [RouteHatchEvent] = []
        stub.onRoute = { event, controller, _ in
            guard let vc = controller as? RouteController, vc.node.props["testId"] == "route-detail" else { return }
            detailHatchEvents.append(event)
            if event == .built {
                vc.navigationItem.hidesBackButton = true
                vc.navigationItem.leftItemsSupplementBackButton = false
                vc.navigationItem.backAction = nil
            }
        }
        let (session, _, nav) = try fixture(scene, natives: stub)
        try pushRoute("open-detail", in: nav)
        let detail = try XCTUnwrap(nav.topViewController as? RouteController)
        let navHost = session.presenter.navigationHost
        XCTAssertEqual(detailHatchEvents, [.built])
        XCTAssertTrue(detail.navigationItem.hidesBackButton, "routeHatch hiding Back stands after push")
        XCTAssertFalse(detail.navigationItem.leftItemsSupplementBackButton, "routeHatch leftItemsSupplementBackButton stands after push")
        XCTAssertNil(detail.navigationItem.backAction, "routeHatch clearing backAction stands after push")
        nav.navigationBar.layoutIfNeeded()
        if !nav.navigationBar.traitCollection.placesVerticalBar {
            XCTAssertFalse(hasVisibleLeadingControl(in: nav.navigationBar, item: detail.navigationItem),
                           "UIKit renders no leading Back control while hidesBackButton is true")
        }

        navHost.prepareRoutes(nav.stackRoutes.compactMap { $0 as? RouteController }, in: nav)
        XCTAssertNil(detail.navigationItem.backAction, "unchanged prepareRoutes must not clobber hatch-cleared backAction")
        XCTAssertTrue(detail.navigationItem.hidesBackButton)
        XCTAssertFalse(detail.navigationItem.leftItemsSupplementBackButton)
        XCTAssertEqual(detailHatchEvents, [.built], "unchanged prepareRoutes must not spuriously re-run routeHatch")

        var sawUnhidden = false
        let obs = detail.navigationItem.observe(\.hidesBackButton, options: [.new]) { _, change in
            if change.newValue == false { sawUnhidden = true }
        }
        defer { obs.invalidate() }
        let titleNode = try XCTUnwrap(node("title-detail"))
        session.presenter.apply(wireBatch([["op": "props", "id": Int(titleNode.id), "set": ["text": "Updated detail title"], "clear": []]]))
        until("detail header reprojected with updated title") {
            detail.navigationItem.title == "Updated detail title"
        }
        XCTAssertFalse(sawUnhidden, "unrelated header reprojection must not transiently unhide Back")
        XCTAssertTrue(detail.navigationItem.hidesBackButton, "hatch hidesBackButton must survive unrelated header reprojection")
        XCTAssertFalse(detail.navigationItem.leftItemsSupplementBackButton, "hatch leftItemsSupplementBackButton must survive unrelated header reprojection")
        XCTAssertNil(detail.navigationItem.backAction, "hatch-cleared backAction must survive unrelated header reprojection")
        XCTAssertEqual(detailHatchEvents, [.built, .changed], "routeHatch still hears header changes")

        var allowReapply = true
        stub.onRoute = { event, controller, _ in
            guard let vc = controller as? RouteController, vc.node.props["testId"] == "route-detail" else { return }
            detailHatchEvents.append(event)
            if allowReapply {
                vc.navigationItem.hidesBackButton = true
                vc.navigationItem.leftItemsSupplementBackButton = false
                vc.navigationItem.backAction = nil
            }
        }
        let beforeDisable = detailHatchEvents.count
        session.presenter.press(try XCTUnwrap(node("detail-toggle-disabled")).id)
        until("routeHatch heard Back disabled") { detailHatchEvents.count > beforeDisable }
        let beforeEnable = detailHatchEvents.count
        session.presenter.press(try XCTUnwrap(node("detail-toggle-disabled")).id)
        until("routeHatch heard Back re-enabled") { detailHatchEvents.count > beforeEnable }
        XCTAssertTrue(detail.navigationItem.hidesBackButton, "routeHatch override stands after canGoBack re-enabled")
        XCTAssertNil(detail.navigationItem.backAction, "routeHatch cleared backAction stands after canGoBack re-enabled")
        XCTAssertEqual(detailHatchEvents.last, .changed)

        allowReapply = false
        let beforeYieldDisable = detailHatchEvents.count
        session.presenter.press(try XCTUnwrap(node("detail-toggle-disabled")).id)
        until("routeHatch heard Back disabled before yield") { detailHatchEvents.count > beforeYieldDisable }
        session.presenter.press(try XCTUnwrap(node("detail-toggle-disabled")).id)
        until("Exact restored hidesBackButton and backAction after hatch yielded") {
            !detail.navigationItem.hidesBackButton && detail.navigationItem.backAction?.identifier == NavigationHost.exactBackActionID
        }
        nav.navigationBar.layoutIfNeeded()
        if !nav.navigationBar.traitCollection.placesVerticalBar {
            XCTAssertTrue(hasVisibleLeadingControl(in: nav.navigationBar, item: detail.navigationItem),
                          "UIKit renders a visible leading Back control once the hatch yields")
        }
    }

    func testHiddenToShownNavigationBarPreservesBuiltRouteHatchOverrides() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "navigation bar requires a hosted window scene") }
        let stub = RouteHatchBackStub()
        var hiddenEvents: [RouteHatchEvent] = []
        var hiddenSawExactBack = false
        var detailEvents: [RouteHatchEvent] = []
        var unhideAuthoredBackOnce = false
        var unhidAuthoredBack = false
        stub.onRoute = { event, controller, _ in
            guard let vc = controller as? RouteController else { return }
            if vc.node.props["testId"] == "route-hidden-start" {
                hiddenEvents.append(event)
                if event == .built {
                    hiddenSawExactBack = vc.navigationItem.backAction?.identifier == NavigationHost.exactBackActionID
                    vc.navigationItem.backAction = nil
                    vc.navigationItem.hidesBackButton = true
                    vc.navigationItem.leftItemsSupplementBackButton = false
                }
            } else if vc.node.props["testId"] == "route-detail" {
                detailEvents.append(event)
                if event == .built {
                    vc.navigationItem.hidesBackButton = true
                    vc.navigationItem.leftItemsSupplementBackButton = false
                    vc.navigationItem.backAction = nil
                } else if unhideAuthoredBackOnce, !unhidAuthoredBack, event == .changed, vc.navigationItem.hidesBackButton {
                    unhidAuthoredBack = true
                    vc.navigationItem.hidesBackButton = false
                }
            }
        }
        let (session, _, nav) = try fixture(scene, natives: stub)

        try pushRoute("open-detail", in: nav)
        let detail = try XCTUnwrap(nav.topViewController as? RouteController)
        XCTAssertEqual(detailEvents, [.built])
        XCTAssertNil(detail.navigationItem.backAction)
        session.presenter.apply(wireBatch([
            ["op": "props", "id": Int(detail.node.id), "set": ["navigationBar": "none"], "clear": []],
        ]))
        until("detail bar hidden") { nav.isNavigationBarHidden }
        session.presenter.apply(wireBatch([
            ["op": "props", "id": Int(detail.node.id), "set": ["navigationBar": "auto"], "clear": []],
        ]))
        until("detail bar visible again") { !nav.isNavigationBarHidden && detail.navigationItem.title != nil }
        XCTAssertNil(detail.navigationItem.backAction, "visibility-only auto->none->auto round trip must preserve hatch-cleared backAction")
        XCTAssertTrue(detail.navigationItem.hidesBackButton, "visibility-only round trip must preserve hatch hidesBackButton")
        XCTAssertFalse(detail.navigationItem.leftItemsSupplementBackButton, "visibility-only round trip must preserve hatch leftItemsSupplementBackButton")

        // Authored Back (appearance="none"): hatch showing UIKit Back must survive auto->none->auto.
        let backDetail = try XCTUnwrap(node("back-detail"))
        unhideAuthoredBackOnce = true
        session.presenter.apply(wireBatch([
            ["op": "style", "id": Int(backDetail.id), "style": ["appearance": "none", "written": ["appearance"]]],
        ]))
        until("hatch unhid UIKit Back for authored Back route") { unhidAuthoredBack && !detail.navigationItem.hidesBackButton }
        session.presenter.apply(wireBatch([
            ["op": "props", "id": Int(detail.node.id), "set": ["navigationBar": "none"], "clear": []],
        ]))
        until("authored-back route bar hidden") { nav.isNavigationBarHidden }
        session.presenter.apply(wireBatch([
            ["op": "props", "id": Int(detail.node.id), "set": ["navigationBar": "auto"], "clear": []],
        ]))
        until("authored-back route bar visible again") { !nav.isNavigationBarHidden }
        XCTAssertFalse(detail.navigationItem.hidesBackButton, "visibility-only round trip must preserve hatch hidesBackButton = false on authored-Back route")
        XCTAssertNil(detail.navigationItem.backAction, "authored-Back route must not gain Exact backAction during hidden round trip")

        let panel = try XCTUnwrap(session.presenter.views.values.first { $0.props["id"] == "panel-sessions" })
        let appNode = try XCTUnwrap(node("app"))
        let existingChildren = (session.presenter.navigationHost.logicalChildren[panel.id] ?? []).map(Int.init)
        let newRouteID: UInt32 = 9001
        let newHeaderID: UInt32 = 9002
        let newBackID: UInt32 = 9003
        let newTitleID: UInt32 = 9004
        let keepRouteID: UInt32 = 9011
        let keepHeaderID: UInt32 = 9012
        let keepBackID: UInt32 = 9013
        let keepTitleID: UInt32 = 9014
        session.presenter.apply(wireBatch([
            ["op": "create", "id": Int(newRouteID), "kind": "view", "props": ["navigationKey": "hidden-start", "navigationBar": "none", "testId": "route-hidden-start"]],
            ["op": "create", "id": Int(newHeaderID), "kind": "view", "props": ["semanticTag": "header"]],
            ["op": "create", "id": Int(newBackID), "kind": "button", "props": ["id": "back", "testId": "hidden-start-back"], "handlers": ["press"]],
            ["op": "create", "id": Int(newTitleID), "kind": "text", "props": ["text": "Hidden Start", "accessibilityRole": "heading"]],
            ["op": "children", "id": Int(newHeaderID), "ids": [Int(newBackID), Int(newTitleID)]],
            ["op": "children", "id": Int(newRouteID), "ids": [Int(newHeaderID)]],
            ["op": "create", "id": Int(keepRouteID), "kind": "view", "props": ["navigationKey": "hidden-keep", "navigationBar": "none", "testId": "route-hidden-keep"]],
            ["op": "create", "id": Int(keepHeaderID), "kind": "view", "props": ["semanticTag": "header"]],
            ["op": "create", "id": Int(keepBackID), "kind": "button", "props": ["id": "back", "testId": "hidden-keep-back"], "handlers": ["press"]],
            ["op": "create", "id": Int(keepTitleID), "kind": "text", "props": ["text": "Hidden Keep", "accessibilityRole": "heading"]],
            ["op": "children", "id": Int(keepHeaderID), "ids": [Int(keepBackID), Int(keepTitleID)]],
            ["op": "children", "id": Int(keepRouteID), "ids": [Int(keepHeaderID)]],
            ["op": "children", "id": Int(panel.id), "ids": existingChildren + [Int(newRouteID), Int(keepRouteID)]],
            ["op": "props", "id": Int(appNode.id), "set": ["navigationKey": "hidden-start"], "clear": []],
        ]))
        until("hidden-bar route pushed") {
            (nav.topViewController as? RouteController)?.node.id == newRouteID && nav.transitionCoordinator == nil
        }
        let hiddenRoute = try XCTUnwrap(nav.topViewController as? RouteController)
        XCTAssertEqual(hiddenEvents, [.built])
        XCTAssertTrue(hiddenSawExactBack, "initially hidden eligible route installs Exact backAction before .built so hatch can clear it")
        XCTAssertEqual(hiddenRoute.projectedHidesBack, false, "hidden-bar route with enabled Back starts with Exact wanting hidesBack == false")
        XCTAssertNil(hiddenRoute.navigationItem.backAction)
        XCTAssertTrue(hiddenRoute.navigationItem.hidesBackButton)
        XCTAssertFalse(hiddenRoute.navigationItem.leftItemsSupplementBackButton)

        var sawUnhidden = false
        let obs = hiddenRoute.navigationItem.observe(\.hidesBackButton, options: [.new]) { _, change in
            if change.newValue == false { sawUnhidden = true }
        }
        defer { obs.invalidate() }
        session.presenter.apply(wireBatch([
            ["op": "props", "id": Int(newRouteID), "set": ["navigationBar": "auto"], "clear": []],
        ]))
        until("route bar became visible") {
            !nav.isNavigationBarHidden && hiddenRoute.navigationItem.title == "Hidden Start"
        }
        XCTAssertFalse(sawUnhidden, "hidden-to-shown transition must not transiently flip hidesBackButton to false")
        XCTAssertNil(hiddenRoute.navigationItem.backAction, "backAction cleared on .built of initially hidden route must stay nil when bar shows")
        XCTAssertTrue(hiddenRoute.navigationItem.hidesBackButton, "hidesBackButton set on .built must survive hidden-to-shown bar transition")
        XCTAssertFalse(hiddenRoute.navigationItem.leftItemsSupplementBackButton, "leftItemsSupplementBackButton set on .built must survive hidden-to-shown bar transition")
        XCTAssertEqual(hiddenEvents, [.built, .changed])

        // Initially hidden route whose hatch leaves backAction untouched keeps Exact's backAction when shown.
        session.presenter.apply(wireBatch([
            ["op": "props", "id": Int(appNode.id), "set": ["navigationKey": "hidden-keep"], "clear": []],
        ]))
        until("hidden-keep route pushed") {
            (nav.topViewController as? RouteController)?.node.id == keepRouteID && nav.transitionCoordinator == nil
        }
        let keepRoute = try XCTUnwrap(nav.topViewController as? RouteController)
        session.presenter.apply(wireBatch([
            ["op": "props", "id": Int(keepRouteID), "set": ["navigationBar": "auto"], "clear": []],
        ]))
        until("hidden-keep bar became visible") {
            !nav.isNavigationBarHidden && keepRoute.navigationItem.title == "Hidden Keep"
        }
        XCTAssertEqual(keepRoute.navigationItem.backAction?.identifier, NavigationHost.exactBackActionID,
                       "untouched Exact backAction must be active after hidden-to-shown transition")
    }

    func testNavigationHatchShowsBarFlipKeepsBuiltRouteHatchOverrides() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "navigation hatch requires a hosted window scene") }
        let stub = RouteHatchBackStub()
        stub.hatchesConnected = false
        var detailEvents: [RouteHatchEvent] = []
        var sawExactBackInBuilt = false
        var navigationCalls = 0
        stub.onNavigation = { _, _, _, _ in
            navigationCalls += 1
            return false
        }
        stub.onRoute = { event, controller, _ in
            guard let vc = controller as? RouteController, vc.node.props["testId"] == "route-detail" else { return }
            detailEvents.append(event)
            if event == .built {
                sawExactBackInBuilt = vc.navigationItem.backAction?.identifier == NavigationHost.exactBackActionID
                vc.navigationItem.hidesBackButton = true
                vc.navigationItem.leftItemsSupplementBackButton = false
                vc.navigationItem.backAction = nil
            }
        }
        let (session, _, nav) = try fixture(scene, natives: stub)
        try pushRoute("open-detail", in: nav)
        let detail = try XCTUnwrap(nav.topViewController as? RouteController)
        XCTAssertFalse(nav.isNavigationBarHidden, "bar starts shown before hatches connect")
        XCTAssertEqual(detail.navigationItem.backAction?.identifier, NavigationHost.exactBackActionID)
        XCTAssertTrue(detailEvents.isEmpty)

        stub.connect()
        until("replayHatches flipped showsBar and ran routeHatch") {
            navigationCalls > 0 && nav.isNavigationBarHidden && !detailEvents.isEmpty
        }
        XCTAssertEqual(detailEvents, [.built])
        XCTAssertTrue(sawExactBackInBuilt, ".built must receive Exact's backAction even when navigationHatch hides the bar")
        XCTAssertTrue(detail.navigationItem.hidesBackButton, "routeHatch hiding Back stands after navigationHatch showsBar flip")
        XCTAssertFalse(detail.navigationItem.leftItemsSupplementBackButton)
        XCTAssertNil(detail.navigationItem.backAction)
        XCTAssertTrue(session.agent(#"{"op":"logs","since":0}"#).contains("showsBar changed after the first frame"))
    }

    func testSyncSplitBackPreservesOverridesHeaderFamilyPerRouteBackAndEndedRoutes() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "split navigation bar requires a hosted window scene") }
        let stub = RouteHatchBackStub()
        var detailEvents: [RouteHatchEvent] = []
        var clearDuringPush = true
        var applyMenloAppearance = false
        var wroteMenloCount = 0
        stub.onRoute = { event, controller, _ in
            guard let vc = controller as? RouteController, vc.node.props["testId"] == "route-detail" else { return }
            detailEvents.append(event)
            if event != .ended {
                vc.navigationItem.hidesBackButton = true
                vc.navigationItem.leftItemsSupplementBackButton = false
                if clearDuringPush, vc.navigationItem.backAction != nil {
                    vc.navigationItem.backAction = nil
                }
                if applyMenloAppearance, let menlo = UIFont(name: "Menlo-Regular", size: 17) {
                    let appearance = UINavigationBarAppearance()
                    appearance.configureWithDefaultBackground()
                    appearance.titleTextAttributes = [.font: menlo]
                    vc.navigationItem.standardAppearance = appearance
                    wroteMenloCount += 1
                }
            }
        }
        let session = try boot("SPLIT_BACK_GUARD", in: scene, compact: true, natives: stub)
        let navHost = session.presenter.navigationHost
        until("collapsed split root settled") {
            navHost.split?.list.topViewController?.viewIfLoaded?.window != nil && !navHost.transitioning
        }
        let columns = try XCTUnwrap(navHost.split)
        session.presenter.press(try XCTUnwrap(node("open-split-detail")).id)
        until("detail pushed in collapsed split") {
            columns.detailRoutes.count == 1 && columns.nested && columns.list.transitionCoordinator == nil
                && columns.detail.transitionCoordinator == nil && !navHost.transitioning
        }
        let detail = try XCTUnwrap(columns.detailRoutes.first)
        XCTAssertTrue(detail.navigationItem.hidesBackButton, "hatch hidesBackButton survives syncSplitBack")
        XCTAssertNil(detail.navigationItem.backAction, "hatch-cleared backAction survives syncSplitBack")
        let countAfterPush = detailEvents.count
        XCTAssertGreaterThanOrEqual(countAfterPush, 1)

        // Stop clearing in hatch after initial push: a one-time clear must survive unchanged syncSplitBack
        // AND real split expand/collapse posture changes.
        clearDuringPush = false
        navHost.syncSplitBack(columns)
        XCTAssertNil(detail.navigationItem.backAction, "unchanged syncSplitBack must not clobber hatch-cleared backAction")
        XCTAssertEqual(detailEvents.count, countAfterPush)

        let headerNode = try XCTUnwrap(HeaderShape.bar(of: detail.node)?.header)
        headerNode.text?.catalog[99] = TextEngine.installedFaces("Georgia")
        applyMenloAppearance = true
        session.presenter.apply(wireBatch([
            ["op": "style", "id": Int(headerNode.id), "style": ["font_family": 99, "written": ["font_family"]]],
        ]))
        until("Georgia header family projected on split detail") {
            (detail.navigationItem.standardAppearance?.titleTextAttributes[.font] as? UIFont)?.familyName == "Georgia"
        }

        let testWindow = try XCTUnwrap(window)
        let compactFrame = testWindow.frame
        resizeSplitWindow(testWindow, frame: CGRect(x: 0, y: 0, width: 1100, height: 800), horizontal: .regular)
        until("split expanded to regular width") {
            !columns.controller.isCollapsed && !columns.nested && !columns.adapting
                && !navHost.splitRecordsPending && detail.projectedBackAction?.active == false
        }
        resizeSplitWindow(testWindow, frame: compactFrame, horizontal: .compact)
        until("split collapsed back") {
            columns.controller.isCollapsed && columns.nested && !columns.adapting
                && detail.projectedBackAction?.active == true
        }
        XCTAssertNil(detail.navigationItem.backAction, "one-time hatch clear must survive real split expand and collapse")

        let menloBeforeSyncSplitBack = wroteMenloCount
        detail.projectedBackAction = ProjectedBackAction(allowed: false, active: false)
        navHost.syncSplitBack(columns)
        XCTAssertEqual(wroteMenloCount, menloBeforeSyncSplitBack + 1, "syncSplitBack re-ran hatch which wrote Menlo")
        XCTAssertEqual((detail.navigationItem.standardAppearance?.titleTextAttributes[.font] as? UIFont)?.familyName, "Georgia",
                       "syncSplitBack must immediately reapply HeaderFamily font over hatch Menlo appearance")
        XCTAssertEqual(detail.navigationItem.backAction?.identifier, NavigationHost.exactBackActionID,
                       "re-enabled Back restores Exact backAction when hatch yields")

        // Expanding while Exact owns backAction clears it and emits .changed.
        let eventsBeforeExactExpand = detailEvents.count
        resizeSplitWindow(testWindow, frame: CGRect(x: 0, y: 0, width: 1100, height: 800), horizontal: .regular)
        until("split expanded while Exact owned backAction") {
            !columns.controller.isCollapsed && !columns.nested && !columns.adapting
                && detail.navigationItem.backAction == nil && detailEvents.count > eventsBeforeExactExpand
        }
        XCTAssertEqual(detailEvents.last, .changed, "clearing Exact backAction on split expand must fire .changed")
        resizeSplitWindow(testWindow, frame: compactFrame, horizontal: .compact)
        until("split collapsed back with Exact backAction restored") {
            columns.controller.isCollapsed && columns.nested && !columns.adapting
                && detail.navigationItem.backAction?.identifier == NavigationHost.exactBackActionID
        }

        let libraryNode = try XCTUnwrap(node("route-library"))
        let appNode = try XCTUnwrap(node("app"))
        let splitBackNode = try XCTUnwrap(node("split-back"))
        let existingSplitChildren = (session.presenter.navigationHost.logicalChildren[appNode.id] ?? []).map(Int.init)
        let secondDetailID: UInt32 = 9101
        let secondHeaderID: UInt32 = 9102
        let secondTitleID: UInt32 = 9103
        let secondBackID: UInt32 = 9104
        applyMenloAppearance = false
        session.presenter.apply(wireBatch([
            ["op": "props", "id": Int(libraryNode.id), "set": ["navigationSplitRestore": "none"], "clear": []],
            ["op": "props", "id": Int(splitBackNode.id), "set": ["disabled": "true"], "clear": []],
            ["op": "create", "id": Int(secondDetailID), "kind": "view", "props": ["navigationKey": "detail-2", "testId": "route-detail-2"]],
            ["op": "create", "id": Int(secondHeaderID), "kind": "view", "props": ["semanticTag": "header"]],
            ["op": "create", "id": Int(secondBackID), "kind": "button", "props": ["id": "back", "testId": "split-back-2"], "handlers": ["press"]],
            ["op": "create", "id": Int(secondTitleID), "kind": "text", "props": ["text": "Detail 2", "accessibilityRole": "heading"]],
            ["op": "children", "id": Int(secondHeaderID), "ids": [Int(secondBackID), Int(secondTitleID)]],
            ["op": "children", "id": Int(secondDetailID), "ids": [Int(secondHeaderID)]],
            ["op": "children", "id": Int(appNode.id), "ids": existingSplitChildren + [Int(secondDetailID)]],
            ["op": "props", "id": Int(appNode.id), "set": ["navigationKey": "detail-2"], "clear": []],
        ]))
        until("second detail pushed over covered detail") {
            columns.detailRoutes.count == 2 && columns.detail.transitionCoordinator == nil && !navHost.transitioning
        }
        let secondDetail = try XCTUnwrap(columns.detailRoutes.last)
        let coveredCount = detailEvents.count
        navHost.syncSplitBack(columns)
        XCTAssertEqual(detail.projectedBackAction?.allowed, false, "covered detail with disabled Back must stay disallowed despite enabled selected route")
        XCTAssertNil(detail.navigationItem.backAction, "covered detail with disabled Back must not receive Exact backAction from selected route")
        XCTAssertEqual(detailEvents.count, coveredCount, "syncSplitBack must not re-hatch covered detail whose per-route Back stayed disabled")

        // Pop secondDetail (keeping its node alive briefly) so secondDetail is ended while columns.nested is true
        // and index 1 would still have routerOwnsBack == true && canInvokeBack == true without the liveness guard.
        var secondEndedEvents: [RouteHatchEvent] = []
        let prevOnRoute = stub.onRoute
        stub.onRoute = { event, controller, key in
            if let vc = controller as? RouteController, vc === secondDetail { secondEndedEvents.append(event) }
            prevOnRoute?(event, controller, key)
        }
        session.presenter.apply(wireBatch([
            ["op": "props", "id": Int(splitBackNode.id), "set": [:], "clear": ["disabled"]],
            ["op": "children", "id": Int(appNode.id), "ids": existingSplitChildren],
            ["op": "props", "id": Int(appNode.id), "set": ["navigationKey": detail.key], "clear": []],
        ]))
        until("second detail popped and ended while first detail remains live") {
            columns.detailRoutes.count == 1 && columns.nested && columns.detail.transitionCoordinator == nil && !navHost.transitioning
                && secondEndedEvents.last == .ended
        }
        let eventsAfterSecondEnd = secondEndedEvents
        secondDetail.navigationItem.backAction = UIAction(title: "", identifier: NavigationHost.exactBackActionID) { _ in }
        secondDetail.projectedBackAction = ProjectedBackAction(allowed: true, active: true, exactAction: secondDetail.navigationItem.backAction)
        columns.detail.setViewControllers([detail, secondDetail], animated: false)
        navHost.syncSplitBack(columns)
        XCTAssertNil(secondDetail.navigationItem.backAction, "syncSplitBack liveness guard clears Exact backAction on ended route even at eligible stack index 1")
        XCTAssertEqual(secondEndedEvents, eventsAfterSecondEnd, "syncSplitBack must not emit .changed or zombie .built after routeHatch(.ended)")
        columns.detail.setViewControllers([detail], animated: false)

        session.presenter.apply(wireBatch([
            ["op": "destroy", "id": Int(secondBackID)],
            ["op": "destroy", "id": Int(secondTitleID)],
            ["op": "destroy", "id": Int(secondHeaderID)],
            ["op": "destroy", "id": Int(secondDetailID)],
        ]))
    }

    func testColdLaunchSyncSplitBackDoesNotFireRouteHatchBeforeConnect() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "split navigation bar requires a hosted window scene") }
        let stub = RouteHatchBackStub()
        stub.hatchesConnected = false
        weak var detailNav: UINavigationController?
        var order: [String] = []
        stub.onNavigation = { nav, _, _, _ in
            if let detailNav, nav === detailNav { order.append("detail-nav") }
            return true
        }
        stub.onRoute = { event, controller, _ in
            guard let vc = controller as? RouteController, vc.node.props["testId"] == "route-detail" else { return }
            order.append("route:\(event)")
        }
        let session = try boot("SPLIT_BACK_GUARD", in: scene, compact: true, natives: stub)
        let navHost = session.presenter.navigationHost
        until("collapsed split root settled") {
            navHost.split?.list.topViewController?.viewIfLoaded?.window != nil && !navHost.transitioning
        }
        let columns = try XCTUnwrap(navHost.split)
        detailNav = columns.detail
        session.presenter.press(try XCTUnwrap(node("open-split-detail")).id)
        until("detail pushed before hatches connect") {
            columns.detailRoutes.count == 1 && columns.nested && !navHost.transitioning
        }
        let detail = try XCTUnwrap(columns.detailRoutes.first)
        XCTAssertFalse(detail.hatched)
        // Simulate a cold-launch split transition after hatchesConnected flips true but before replayHatches runs.
        stub.hatchesConnected = true
        detail.projectedBackAction = nil
        detail.navigationItem.backAction = nil
        navHost.syncSplitBack(columns)
        XCTAssertTrue(order.isEmpty, "syncSplitBack must not run routeHatch(.built) on unhatched route ahead of navigationHatch")
        XCTAssertEqual(detail.navigationItem.backAction?.identifier, NavigationHost.exactBackActionID)

        stub.connect()
        until("replayHatches ran detail navigation then route") { order.contains("route:built") }
        let firstNav = try XCTUnwrap(order.firstIndex(of: "detail-nav"))
        let firstRoute = try XCTUnwrap(order.firstIndex(of: "route:built"))
        XCTAssertLessThan(firstNav, firstRoute, "detail navigationHatch must run before routeHatch(.built) on cold launch")
    }

    func testHiddenBarAuthoredBackAndEligibilityChangesProjectBeforeHatch() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "navigation bar requires a hosted window scene") }
        let stub = RouteHatchBackStub()
        var hiddenAuthoredBuilt = false
        var permitHiddenUnhide = false
        var didHiddenUnhide = false
        stub.onRoute = { event, controller, _ in
            guard let c = controller as? RouteController else { return }
            if c.node.id == 9201, event == .built {
                hiddenAuthoredBuilt = true
                XCTAssertTrue(c.navigationItem.hidesBackButton, "initially hidden authored-Back route starts with hidesBackButton == true before .built")
                XCTAssertNil(c.navigationItem.backAction, "initially hidden authored-Back route does not install Exact backAction")
                c.navigationItem.hidesBackButton = false
            } else if c.node.props["testId"] == "route-detail" {
                if event == .built {
                    c.navigationItem.hidesBackButton = true
                    c.navigationItem.backAction = nil
                } else if permitHiddenUnhide, !didHiddenUnhide, event == .changed {
                    XCTAssertTrue(c.navigationItem.hidesBackButton, "disabling Back while hidden must project hidesBackButton == true before .changed")
                    c.navigationItem.hidesBackButton = false
                    didHiddenUnhide = true
                }
            }
        }
        let (session, _, nav) = try fixture(scene, natives: stub)

        // 1. Disabling Back while hidden updates projectedHidesBack before .changed so hatch overrides survive reveal.
        try pushRoute("open-detail", in: nav)
        let detail = try XCTUnwrap(nav.topViewController as? RouteController)
        session.presenter.apply(wireBatch([
            ["op": "props", "id": Int(detail.node.id), "set": ["navigationBar": "none"], "clear": []],
        ]))
        until("detail bar hidden") { nav.isNavigationBarHidden }
        permitHiddenUnhide = true
        let backDetail = try XCTUnwrap(node("back-detail"))
        session.presenter.apply(wireBatch([
            ["op": "props", "id": Int(backDetail.id), "set": ["disabled": "true"], "clear": []],
        ]))
        until("hidden disabled hatch unhid back") { didHiddenUnhide && detail.projectedBackAction?.allowed == false && !detail.navigationItem.hidesBackButton }
        session.presenter.apply(wireBatch([
            ["op": "props", "id": Int(detail.node.id), "set": ["navigationBar": "auto"], "clear": []],
        ]))
        until("detail revealed after hidden disable") { !nav.isNavigationBarHidden }
        XCTAssertFalse(detail.navigationItem.hidesBackButton, "reveal must preserve hatch hidesBackButton = false applied after hidden disable")

        // 2. Re-enabling Back while hidden restores both hidesBackButton = false and Exact backAction when hatch yields.
        session.presenter.apply(wireBatch([
            ["op": "props", "id": Int(detail.node.id), "set": ["navigationBar": "none"], "clear": []],
        ]))
        until("detail hidden again") { nav.isNavigationBarHidden }
        session.presenter.apply(wireBatch([
            ["op": "props", "id": Int(backDetail.id), "set": [:], "clear": ["disabled"]],
        ]))
        until("hidden re-enable restored backAction and hidesBackButton") {
            detail.projectedBackAction?.allowed == true
                && detail.navigationItem.backAction?.identifier == NavigationHost.exactBackActionID
                && !detail.navigationItem.hidesBackButton
        }
        session.presenter.apply(wireBatch([
            ["op": "props", "id": Int(detail.node.id), "set": ["navigationBar": "auto"], "clear": []],
        ]))
        until("detail visible after hidden re-enable") { !nav.isNavigationBarHidden }
        XCTAssertFalse(detail.navigationItem.hidesBackButton)
        XCTAssertEqual(detail.navigationItem.backAction?.identifier, NavigationHost.exactBackActionID)

        // 3. Initially hidden route with authored Back (appearance="none"): .built hidesBackButton = false survives first reveal
        // and also survives toggling header appearance="none" while the Back button stays authored.
        let panel = try XCTUnwrap(session.presenter.views.values.first { $0.props["id"] == "panel-sessions" })
        let appNode = try XCTUnwrap(node("app"))
        let existingChildren = (session.presenter.navigationHost.logicalChildren[panel.id] ?? []).map(Int.init)
        session.presenter.apply(wireBatch([
            ["op": "create", "id": 9201, "kind": "view", "props": ["navigationKey": "hidden-authored", "navigationBar": "none"]],
            ["op": "create", "id": 9202, "kind": "view", "props": ["semanticTag": "header"]],
            ["op": "create", "id": 9203, "kind": "button", "props": ["id": "back"], "handlers": ["press"]],
            ["op": "style", "id": 9203, "style": ["appearance": "none", "written": ["appearance"]]],
            ["op": "create", "id": 9204, "kind": "text", "props": ["text": "Hidden Authored", "accessibilityRole": "heading"]],
            ["op": "children", "id": 9202, "ids": [9203, 9204]],
            ["op": "children", "id": 9201, "ids": [9202]],
            ["op": "children", "id": Int(panel.id), "ids": existingChildren + [9201]],
            ["op": "props", "id": Int(appNode.id), "set": ["navigationKey": "hidden-authored"], "clear": []],
        ]))
        until("hidden authored-Back route arrived") {
            (nav.topViewController as? RouteController)?.node.id == 9201 && nav.isNavigationBarHidden && nav.transitionCoordinator == nil && hiddenAuthoredBuilt
        }
        let hiddenAuthored = try XCTUnwrap(nav.topViewController as? RouteController)
        session.presenter.apply(wireBatch([
            ["op": "props", "id": 9201, "set": ["navigationBar": "auto"], "clear": []],
        ]))
        until("hidden authored-Back route revealed") { !nav.isNavigationBarHidden && hiddenAuthored.navigationItem.title == "Hidden Authored" }
        XCTAssertFalse(hiddenAuthored.navigationItem.hidesBackButton, "first reveal must preserve .built hidesBackButton = false on authored-Back route")
        XCTAssertNil(hiddenAuthored.navigationItem.backAction)

        // Adding and removing appearance="none" on the header while its Back button stays authored must not flip eligibility or clobber hidesBackButton.
        session.presenter.apply(wireBatch([
            ["op": "style", "id": 9202, "style": ["appearance": "none", "written": ["appearance"]]],
        ]))
        until("header appearance=none hid bar") { nav.isNavigationBarHidden }
        XCTAssertNil(hiddenAuthored.navigationItem.backAction, "header opt-out with authored child Back must not install Exact backAction")
        XCTAssertFalse(hiddenAuthored.navigationItem.hidesBackButton)
        session.presenter.apply(wireBatch([
            ["op": "style", "id": 9202, "style": ["appearance": "auto", "written": []]],
        ]))
        until("header appearance restored bar") { !nav.isNavigationBarHidden }
        XCTAssertFalse(hiddenAuthored.navigationItem.hidesBackButton, "removing header opt-out must preserve .built hidesBackButton = false")
        XCTAssertNil(hiddenAuthored.navigationItem.backAction)
    }

    private func resizeSplitWindow(_ window: UIWindow, frame: CGRect, horizontal: UIUserInterfaceSizeClass) {
        window.frame = frame
        window.rootViewController?.view.subviews.first?.frame = window.bounds
        window.traitOverrides.horizontalSizeClass = horizontal
        window.layoutIfNeeded()
    }

    private func endCurrentSession() {
        session?.destroy()
        session = nil
        window?.isHidden = true
        window?.rootViewController = nil
        window?.windowScene = nil
        window = nil
    }

    func testSplitPosturePreservesBuiltOnlyClearCustomActionAndExpandedClear() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "split navigation bar requires a hosted window scene") }

        // 1. First compact split push clearing backAction ONLY on .built keeps nil after nesting.
        do {
            let stub = RouteHatchBackStub()
            stub.onRoute = { event, controller, _ in
                guard let c = controller as? RouteController, c.node.props["testId"] == "route-detail" else { return }
                if event == .built { c.navigationItem.backAction = nil }
            }
            let session = try boot("SPLIT_BACK_GUARD", in: scene, compact: true, natives: stub)
            let host = session.presenter.navigationHost
            until("compact root") { host.split?.list.topViewController?.viewIfLoaded?.window != nil && !host.transitioning }
            let columns = try XCTUnwrap(host.split)
            session.presenter.press(try XCTUnwrap(node("open-split-detail")).id)
            until("detail nested") {
                columns.nested && columns.detailRoutes.count == 1 && columns.detail.transitionCoordinator == nil
                    && columns.list.transitionCoordinator == nil && !host.transitioning
            }
            XCTAssertNil(columns.detailRoutes.first?.navigationItem.backAction,
                         "first compact split push must preserve a .built-only backAction = nil clear")
            endCurrentSession()
        }

        // 2. Custom hatch-owned UIAction survives expand/collapse, and clearing it while expanded stays nil on collapse.
        do {
            let stub = RouteHatchBackStub()
            let customID = UIAction.Identifier("test.split.custom.back")
            var phase = 0
            var installedCustom = false
            var clearedWhileExpanded = false
            stub.onRoute = { event, controller, _ in
                guard let c = controller as? RouteController, c.node.props["testId"] == "route-detail", event != .ended else { return }
                if phase == 1, !installedCustom, c.projectedBackAction?.active == false {
                    c.navigationItem.backAction = UIAction(title: "Custom", identifier: customID) { _ in }
                    installedCustom = true
                } else if phase == 2, !clearedWhileExpanded, c.navigationItem.backAction?.identifier == customID {
                    c.navigationItem.backAction = nil
                    clearedWhileExpanded = true
                }
            }
            let session = try boot("SPLIT_BACK_GUARD", in: scene, compact: true, natives: stub)
            let host = session.presenter.navigationHost
            until("compact root 2") { host.split?.list.topViewController?.viewIfLoaded?.window != nil && !host.transitioning }
            let columns = try XCTUnwrap(host.split)
            session.presenter.press(try XCTUnwrap(node("open-split-detail")).id)
            until("detail nested 2") {
                columns.nested && columns.detailRoutes.count == 1 && columns.detail.transitionCoordinator == nil
                    && columns.list.transitionCoordinator == nil && !host.transitioning
            }
            let detail = try XCTUnwrap(columns.detailRoutes.first)
            let testWindow = try XCTUnwrap(window)
            let compactFrame = testWindow.frame

            // Expand -> install custom backAction -> collapse -> expand: custom backAction must survive both transitions.
            phase = 1
            resizeSplitWindow(testWindow, frame: CGRect(x: 0, y: 0, width: 1100, height: 800), horizontal: .regular)
            until("expanded with custom backAction") {
                !columns.controller.isCollapsed && !columns.nested && !columns.adapting
                    && installedCustom && detail.navigationItem.backAction?.identifier == customID
            }
            resizeSplitWindow(testWindow, frame: compactFrame, horizontal: .compact)
            until("collapsed with custom backAction preserved") {
                columns.controller.isCollapsed && columns.nested && !columns.adapting && detail.projectedBackAction?.active == true
            }
            XCTAssertEqual(detail.navigationItem.backAction?.identifier, customID, "hatch-owned custom backAction must survive collapse")

            resizeSplitWindow(testWindow, frame: CGRect(x: 0, y: 0, width: 1100, height: 800), horizontal: .regular)
            until("re-expanded with custom backAction preserved") {
                !columns.controller.isCollapsed && !columns.nested && !columns.adapting && detail.projectedBackAction?.active == false
            }
            XCTAssertEqual(detail.navigationItem.backAction?.identifier, customID, "hatch-owned custom backAction must survive expand")

            // Clear custom backAction while expanded, then collapse: nil override must survive collapse.
            phase = 2
            let titleNode = try XCTUnwrap(node("split-title"))
            session.presenter.apply(wireBatch([
                ["op": "props", "id": Int(titleNode.id), "set": ["text": "Updated Split Title"], "clear": []],
            ]))
            until("hatch cleared custom action while expanded") { clearedWhileExpanded && detail.navigationItem.backAction == nil }
            phase = 3
            resizeSplitWindow(testWindow, frame: compactFrame, horizontal: .compact)
            until("collapsed after expanded clear") {
                columns.controller.isCollapsed && columns.nested && !columns.adapting && detail.projectedBackAction?.active == true
            }
            XCTAssertNil(detail.navigationItem.backAction, "hatch clearing backAction while expanded must survive split collapse")
        }
    }

    func testInteractiveTablistAuthoredBackPreservesOverridesAcrossVisibilityRoundTrip() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "navigation bar requires a hosted window scene") }
        let stub = RouteHatchBackStub()
        var builtRoute = false
        stub.onRoute = { event, controller, _ in
            guard let c = controller as? RouteController, c.node.id == 9301, event == .built else { return }
            builtRoute = true
            XCTAssertTrue(c.navigationItem.hidesBackButton, "springloaded tablist named back stays authored so hidesBackButton starts true")
            XCTAssertNil(c.navigationItem.backAction)
            c.navigationItem.hidesBackButton = false
            c.navigationItem.backAction = nil
        }
        let (session, _, nav) = try fixture(scene, natives: stub)
        let panel = try XCTUnwrap(session.presenter.views.values.first { $0.props["id"] == "panel-sessions" })
        let appNode = try XCTUnwrap(node("app"))
        let existingChildren = (session.presenter.navigationHost.logicalChildren[panel.id] ?? []).map(Int.init)
        session.presenter.apply(wireBatch([
            ["op": "create", "id": 9301, "kind": "view", "props": ["navigationKey": "spring-back"]],
            ["op": "create", "id": 9302, "kind": "view", "props": ["semanticTag": "header"]],
            ["op": "create", "id": 9303, "kind": "view", "props": ["id": "back", "accessibilityRole": "tablist"], "handlers": ["press"]],
            ["op": "create", "id": 9304, "kind": "button", "props": ["accessibilityRole": "tab", "springload": "true"], "handlers": ["press"]],
            ["op": "create", "id": 9305, "kind": "text", "props": ["text": "Tab"]],
            ["op": "create", "id": 9306, "kind": "text", "props": ["text": "Spring Back", "accessibilityRole": "heading"]],
            ["op": "children", "id": 9304, "ids": [9305]],
            ["op": "children", "id": 9303, "ids": [9304]],
            ["op": "children", "id": 9302, "ids": [9303, 9306]],
            ["op": "children", "id": 9301, "ids": [9302]],
            ["op": "children", "id": Int(panel.id), "ids": existingChildren + [9301]],
            ["op": "props", "id": Int(appNode.id), "set": ["navigationKey": "spring-back"], "clear": []],
        ]))
        until("spring-back route built") {
            (nav.topViewController as? RouteController)?.node.id == 9301 && !nav.isNavigationBarHidden && nav.transitionCoordinator == nil && builtRoute
        }
        let route = try XCTUnwrap(nav.topViewController as? RouteController)
        XCTAssertFalse(route.navigationItem.hidesBackButton)
        XCTAssertNil(route.navigationItem.backAction)

        session.presenter.apply(wireBatch([
            ["op": "props", "id": 9301, "set": ["navigationBar": "none"], "clear": []],
        ]))
        until("spring-back hidden") { nav.isNavigationBarHidden }
        XCTAssertNil(route.navigationItem.backAction, "hiding bar on interactive-tablist authored back must not install Exact backAction")
        XCTAssertFalse(route.navigationItem.hidesBackButton, "hiding bar must preserve hatch hidesBackButton = false")

        session.presenter.apply(wireBatch([
            ["op": "props", "id": 9301, "set": ["navigationBar": "auto"], "clear": []],
        ]))
        until("spring-back visible again") { !nav.isNavigationBarHidden }
        XCTAssertNil(route.navigationItem.backAction, "revealing bar must keep backAction cleared")
        XCTAssertFalse(route.navigationItem.hidesBackButton, "revealing bar must preserve hatch hidesBackButton = false")
    }

    func testSplitExpansionPreservesHatchActionReusingExactIdentifierAndIgnoresReentrantExactWrites() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "split navigation bar requires a hosted window scene") }

        // 1. Hatch replacing Exact's backAction with a new UIAction carrying exactBackActionID survives expand/collapse.
        do {
            let stub = RouteHatchBackStub()
            var customFired = 0
            var replacedAction: UIAction?
            stub.onRoute = { event, controller, _ in
                guard let c = controller as? RouteController, c.node.props["testId"] == "route-detail", event == .built else { return }
                let custom = UIAction(title: "Custom", identifier: NavigationHost.exactBackActionID) { _ in
                    customFired += 1
                }
                c.navigationItem.backAction = custom
                replacedAction = c.navigationItem.backAction
            }
            let session = try boot("SPLIT_BACK_GUARD", in: scene, compact: true, natives: stub)
            let host = session.presenter.navigationHost
            until("compact root reuse-id") { host.split?.list.topViewController?.viewIfLoaded?.window != nil && !host.transitioning }
            let columns = try XCTUnwrap(host.split)
            session.presenter.press(try XCTUnwrap(node("open-split-detail")).id)
            until("detail nested reuse-id") {
                columns.nested && columns.detailRoutes.count == 1 && columns.detail.transitionCoordinator == nil
                    && columns.list.transitionCoordinator == nil && !host.transitioning && replacedAction != nil
            }
            let detail = try XCTUnwrap(columns.detailRoutes.first)
            let expected = try XCTUnwrap(replacedAction)
            XCTAssertTrue(detail.navigationItem.backAction === expected)

            let testWindow = try XCTUnwrap(window)
            let compactFrame = testWindow.frame
            resizeSplitWindow(testWindow, frame: CGRect(x: 0, y: 0, width: 1100, height: 800), horizontal: .regular)
            until("expanded reuse-id") {
                !columns.controller.isCollapsed && !columns.nested && !columns.adapting && detail.projectedBackAction?.active == false
            }
            XCTAssertTrue(detail.navigationItem.backAction === expected, "split expansion must not clear a hatch-owned action reusing exactBackActionID")

            resizeSplitWindow(testWindow, frame: compactFrame, horizontal: .compact)
            until("collapsed reuse-id") {
                columns.controller.isCollapsed && columns.nested && !columns.adapting && detail.projectedBackAction?.active == true
            }
            XCTAssertTrue(detail.navigationItem.backAction === expected, "split re-collapse must not overwrite a hatch-owned action reusing exactBackActionID")
            detail.navigationItem.backAction?.performWithSender(nil, target: nil)
            XCTAssertEqual(customFired, 1, "preserved hatch-owned action must keep its custom handler")

            endCurrentSession()
        }

        // 2. Re-entrant projectBackAction write, nil-clear + nested projection, and nested KVO observer replacement.
        do {
            let stub = RouteHatchBackStub()
            weak var hostRef: NavigationHost?
            var phase = 0
            var triggeredReentrantClear = false
            var triggeredClearBeforeNestedCollapse = false
            stub.onRoute = { event, controller, _ in
                guard let c = controller as? RouteController, c.node.props["testId"] == "route-detail", event == .changed,
                      let host = hostRef else { return }
                if phase == 1, !triggeredReentrantClear {
                    triggeredReentrantClear = true
                    host.projectBackAction(c, canGoBack: true, ownsBack: false)
                } else if phase == 2, !triggeredClearBeforeNestedCollapse {
                    triggeredClearBeforeNestedCollapse = true
                    // Install then clear a custom action while active == false, then synchronously re-enter projectBackAction(ownsBack: true).
                    c.navigationItem.backAction = UIAction(title: "Temp") { _ in }
                    c.navigationItem.backAction = nil
                    host.projectBackAction(c, canGoBack: true, ownsBack: true)
                }
            }
            let (session, _, nav) = try fixture(scene, natives: stub)
            let host = session.presenter.navigationHost
            hostRef = host
            try pushRoute("open-detail", in: nav)
            let detail = try XCTUnwrap(nav.topViewController as? RouteController)
            let titleNode = try XCTUnwrap(node("title-detail"))

            // 2a. Exact's own re-entrant write inside routeHatch must not latch overriddenByHatch.
            phase = 1
            session.presenter.apply(wireBatch([
                ["op": "props", "id": Int(titleNode.id), "set": ["text": "Trigger Reentrant"], "clear": []],
            ]))
            until("reentrant projectBackAction ran") { triggeredReentrantClear && detail.navigationItem.backAction == nil }
            XCTAssertEqual(detail.projectedBackAction?.overriddenByHatch, false, "Exact's own re-entrant write inside routeHatch must not mark overriddenByHatch")

            // 2b. Hatch writing nil while active == false followed by synchronous nested ownsBack == true keeps nil.
            phase = 2
            session.presenter.apply(wireBatch([
                ["op": "props", "id": Int(titleNode.id), "set": ["text": "Trigger Clear Then Collapse"], "clear": []],
            ]))
            until("clear then nested collapse ran") { triggeredClearBeforeNestedCollapse }
            XCTAssertNil(detail.navigationItem.backAction, "hatch nil-clear must take effect before nested projection runs")
            XCTAssertEqual(detail.projectedBackAction?.overriddenByHatch, true)

            // 2c. External KVO observer replacing Exact's backAction synchronously inside Exact's setter is NOT Exact-owned.
            phase = 3
            host.projectBackAction(detail, canGoBack: false, ownsBack: false)
            var replacing = false
            var observerReplacement: UIAction?
            let appObserver = detail.navigationItem.observe(\.backAction, options: []) { item, _ in
                guard !replacing, item.backAction != nil else { return }
                replacing = true
                let appAction = UIAction(title: "Observer", identifier: NavigationHost.exactBackActionID) { _ in }
                item.backAction = appAction
                observerReplacement = item.backAction
                replacing = false
            }
            defer { appObserver.invalidate() }
            host.projectBackAction(detail, canGoBack: true, ownsBack: true)
            let expectedReplacement = try XCTUnwrap(observerReplacement)
            XCTAssertTrue(detail.navigationItem.backAction === expectedReplacement)
            XCTAssertEqual(detail.projectedBackAction?.overriddenByHatch, true)
            host.projectBackAction(detail, canGoBack: true, ownsBack: false)
            XCTAssertTrue(detail.navigationItem.backAction === expectedReplacement,
                          "ownsBack = false must not clear an action written synchronously by an external observer")
        }
    }
}

final class RouteHatchBackStub: NativeModuleHosting {
    var onRoute: ((RouteHatchEvent, AnyObject, String) -> Void)?
    var onNavigation: ((AnyObject, Bool, Bool, String) -> Bool)?
    weak var session: ExactSession?
    var diagnostics: (any HatchDiagnosing)? { nil }
    var hatchIncarnation: UInt32 { 1 }
    var isEmpty: Bool { false }
    var hatchesConnected = true
    var hasTabContainerHatch: Bool { false }
    var hasAppModule: Bool { true }
    var onHatchesConnected: (() -> Void)?
    func connect() {
        hatchesConnected = true
        onHatchesConnected?()
    }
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
    var hasTabHatches: Bool { false }
    func tabsHatch(_ controller: AnyObject?, event: UInt32, index: Int) {}
    func tabContainerHatch(names: [String], nodes: [UInt32], selected: Int, controllers: [AnyObject]) -> AnyObject? { nil }
    func tabNodesChanged(_ nodes: [UInt32]) {}
    func navigationHatch(_ controller: AnyObject, built: Bool, showsBar: Bool, label: String) -> Bool {
        onNavigation?(controller, built, showsBar, label) ?? showsBar
    }
    func routeHatch(_ event: RouteHatchEvent, controller: AnyObject, navigation: AnyObject?, scroll: AnyObject?, key: String, dataset: String?) {
        onRoute?(event, controller, key)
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
