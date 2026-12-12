#if os(iOS)
import UIKit
import XCTest
@testable import ExactKit
@testable import ExactNavigation

/// LLP 1127 D4, D19 on UIKit: a tab whose first route asks splits by its window's size class, on a phone as on an
/// iPad.
extension SplitIOSTests {
    /// A tab whose first route asks splits by its window's size class on any device: its detail goes on top of
    /// the list in a compact window and back beside it, its row selected, in a regular one.
    func testATabThatAsksCollapsesInACompactWindowAndExpandsAgain() throws {
        guard hostedWindowScene() != nil else { throw missing("scene", "UIKit presents a selected tab in its window scene") }
        let session = try boot("SPLIT_TABS", size: CGSize(width: 1100, height: 800), width: .regular)
        let nav = session.presenter.navigationHost, agent = Agent(session: session)
        let tabs = try XCTUnwrap(nav.tabController)
        let columns = try split(session)
        until("Library has two columns") {
            !columns.controller.isCollapsed && columns.controller.view.window === window && tabs.selectedViewController === nav.tabStack(0)
                && !agent.nativeInFlight()
        }
        try tap(session, "library-North")
        let row = try node(session, "library-North").id
        until("North is selected") { columns.sidebarRow == row && columns.shown.count == 2 && !agent.nativeInFlight() }
        try tap(session, "open-notes")
        until("Notes is in the detail") { columns.detailRoutes.count == 2 && !agent.nativeInFlight() }
        let notes = columns.detail.topViewController
        window?.traitOverrides.horizontalSizeClass = .compact
        until("compact, Notes is on top of the list") {
            columns.controller.isCollapsed && columns.nested && columns.front.topViewController === notes && !agent.nativeInFlight()
        }
        window?.traitOverrides.horizontalSizeClass = .regular
        until("regular, Notes is beside North") {
            !columns.controller.isCollapsed && columns.detail.topViewController === notes && columns.sidebarRow == row && !agent.nativeInFlight()
        }
        XCTAssertNil(agent.back()["error"])
        until("Back returns to North") { columns.detailRoutes.count == 1 && columns.sidebarRow == row && !agent.nativeInFlight() }
    }

    /// A reselect of the tab while the inspector's column shows the selected visit, a book's Info, ends at the tab's
    /// list, past Info and the book, as UIKit's pop of a tab's stack to its root takes everything above the root
    /// (the inspector, LLP 1127 §7)
    func testAReselectUnderTheInspectorEndsAtTheTabsList() throws {
        guard #available(iOS 26.0, *) else { throw XCTSkip("the inspector's column is iOS 26's") }
        guard hostedWindowScene() != nil else { throw missing("scene", "UIKit presents a selected tab in its window scene") }
        let session = try boot("SPLIT_TABS", size: CGSize(width: 1100, height: 800), width: .regular)
        let nav = session.presenter.navigationHost, agent = Agent(session: session)
        let tabs = try XCTUnwrap(nav.tabController)
        let columns = try split(session)
        until("Library has two columns") {
            !columns.controller.isCollapsed && tabs.selectedViewController === nav.tabStack(0) && !agent.nativeInFlight()
        }
        let list = nav.shownKeys
        try tap(session, "library-North")
        until("North is in the detail") { columns.shown.count == 2 && !agent.nativeInFlight() }
        try tap(session, "open-info")
        until("its Info is in the inspector's column") {
            columns.inspecting != nil && columns.controller.transitionCoordinator == nil && !agent.nativeInFlight()
        }
        tapTab(tabs, 0)
        until("the reselect ends at Library's list") {
            nav.shownKeys == list && columns.inspecting == nil && columns.detailRoutes.isEmpty && !agent.nativeInFlight()
        }
    }

    /// @ref LLP 1127 D4 — in a tab as outside one, a launch no link started opens at the start location, here a
    /// book, and a compact window shows the tab's list first with the book kept behind it.
    func testALaunchAtTheStartLocationShowsATabsListWhenCompact() throws {
        guard hostedWindowScene() != nil else { throw missing("scene", "UIKit presents a selected tab in its window scene") }
        let was = ExactSession.startLocation
        ExactSession.startLocation = "/book/North"
        defer { ExactSession.startLocation = was }
        let session = try boot("SPLIT_TABS")
        XCTAssertEqual(session.openedAt, .start)
        let columns = try split(session), agent = Agent(session: session)
        until("collapsed") { columns.controller.isCollapsed && !agent.nativeInFlight() }
        XCTAssertFalse(columns.nested, "the list on top")
        XCTAssertEqual(columns.kept.count, 1, "the book kept behind the list")
    }

    /// A launch a link started shows the link's book on top of the tab's list in a compact window.
    func testALaunchALinkStartedShowsATabsDetailWhenCompact() throws {
        guard hostedWindowScene() != nil else { throw missing("scene", "UIKit presents a selected tab in its window scene") }
        let session = try boot("SPLIT_TABS", link: "/book/North")
        XCTAssertEqual(session.openedAt, .named)
        let columns = try split(session), agent = Agent(session: session)
        until("the book on top of the list") { columns.controller.isCollapsed && columns.nested && !agent.nativeInFlight() }
    }

    /// Leaving a paired split's tab while a projection is pending drops its `FrameClock` request so the display link
    /// does not run at full rate off-tab, and returning to the tab re-projects and settles the split.
    func testLeavingAPairedSplitTabDropsFrameClockAndReturningReprojects() throws {
        guard hostedWindowScene() != nil else { throw missing("scene", "UIKit presents a selected tab in its window scene") }
        let session = try boot("SPLIT_PAIRED_TABS", size: CGSize(width: 1100, height: 800), width: .regular)
        let nav = session.presenter.navigationHost, agent = Agent(session: session)
        let tabs = try XCTUnwrap(nav.tabController)
        let columns = try split(session)
        let state = columns.searchState
        until("Library is a paired split with two columns") {
            !columns.controller.isCollapsed && columns.paired && columns.pairedSearch != nil
                && tabs.selectedViewController === nav.tabStack(0) && !agent.nativeInFlight()
        }
        try tap(session, "library-North")
        until("North is shown beside Library") { columns.detailRoutes.count == 1 && !agent.nativeInFlight() }

        // 1. Leave the tab while a paired projection is pending (with detail concealed, which only settlement removes).
        state.concealDetail(in: columns.detail.view)
        nav.scheduleSplitProjection()
        XCTAssertTrue(FrameClock.shared.wants(state), "pending projection registers with FrameClock")
        XCTAssertTrue(state.detailConcealed, "detail is concealed until projection settles")

        tapTab(tabs, 1)
        until("Profile tab is active") { nav.split == nil && tabs.selectedIndex == 1 && !agent.nativeInFlight() }
        XCTAssertFalse(FrameClock.shared.wants(state), "leaving the paired split's tab drops FrameClock")
        XCTAssertFalse(state.pending, "paused off-tab projection clears pending")
        XCTAssertTrue(state.paused, "leaving with a pending projection marks it paused for return")
        RunLoop.main.run(until: Date().addingTimeInterval(0.08))
        XCTAssertFalse(FrameClock.shared.wants(state), "FrameClock stays dropped while on another tab")

        // 2. Returning to the paired split's tab resumes and settles the paused projection.
        tapTab(tabs, 0)
        until("Library tab returns and settles its paused projection") {
            nav.split === columns && tabs.selectedIndex == 0 && !state.paused && !state.pending
                && !state.detailConcealed && !FrameClock.shared.wants(state) && !agent.nativeInFlight()
        }
        XCTAssertEqual(columns.detailRoutes.count, 1, "North remains in the detail column after return")
    }
}
#endif
