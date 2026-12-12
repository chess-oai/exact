#if os(iOS)
import UIKit
import XCTest
import ExactCore
@testable import ExactKit
@testable import ExactNavigation
@testable import ExactGroupedLists

/// LLP 1127 D1 ("A third column", #3502) on UIKit: a stack whose asking root pushes an
/// asking middle route installs a `.tripleColumn` `UISplitViewController` with primary (`list`),
/// supplementary (`supplementary`), and secondary (`detail`) navigation controllers.
/// bun host/apple/build.mjs --test --ios --only SplitTripleIOSTests
final class SplitTripleIOSTests: XCTestCase {
    private var window: UIWindow?
    private var session: ExactSession?

    override func tearDown() {
        session?.destroy()
        window?.isHidden = true
        window = nil
        session = nil
        super.tearDown()
    }

    private func boot(in scene: UIWindowScene, size: CGSize = CGSize(width: 1366, height: 1024),
                      width: UIUserInterfaceSizeClass = .regular) throws -> ExactSession {
        if ExactEnv.authoredChrome { throw XCTSkip("under the agent's chrome the stack is not split") }
        let plan = try fixturePlan("SPLIT_TRIPLE")
        ExactGroupedLists.install()
        let session = ExactApp.shared.makeSession(label: "split-triple-\(UUID().uuidString)")
        self.session = session
        let view = ExactView(session: session), host = UIViewController()
        let window = UIWindow(windowScene: scene)
        window.frame = CGRect(origin: .zero, size: size)
        window.traitOverrides.horizontalSizeClass = width
        window.rootViewController = host
        window.makeKeyAndVisible()
        host.view.addSubview(view)
        self.window = window
        XCTAssertNil(session.boot(plan: plan, size: window.bounds.size).error)
        view.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        view.frame = host.view.bounds
        view.layoutIfNeeded()
        return session
    }

    private func until(_ what: String, _ done: () -> Bool) { waitFor(what, cap: 20, done) }

    private func split(_ session: ExactSession) throws -> SplitIOS {
        let navigation = session.presenter.navigationHost, agent = Agent(session: session)
        until("triple split installed and at rest") {
            navigation.split != nil && navigation.split?.atRest == true && !agent.nativeInFlight()
        }
        return try XCTUnwrap(navigation.split)
    }

    private func node(_ session: ExactSession, _ testId: String) throws -> NodeView {
        try XCTUnwrap(session.presenter.views.values.first { $0.props["testId"] == testId }, testId)
    }

    private func has(_ session: ExactSession, _ testId: String) -> Bool {
        session.presenter.views.values.contains { $0.props["testId"] == testId }
    }

    private func tap(_ session: ExactSession, _ testId: String) throws {
        let target = try node(session, testId)
        if let split = session.presenter.navigationHost.split, !split.controller.isCollapsed,
           let root = split.list.stackRoutes.first?.viewIfLoaded, target.isDescendant(of: root), !split.showsList {
            split.controller.show(.primary)
            let agent = Agent(session: session)
            until("primary shown to tap \(testId)") { split.showsList && split.atRest && !agent.nativeInFlight() }
        }
        if let lists = session.presenter.groupedLists as? GroupedListHost, lists.draws(target.id) {
            until("row \(testId) in window") {
                if case let .view(cell, _)? = lists.shown(target) { return cell.window != nil }
                return false
            }
        }
        XCTAssertNil(Agent(session: session).tap(["id": Int(target.id)])["error"], "tap \(testId)")
    }

    private func resize(_ size: CGSize, _ width: UIUserInterfaceSizeClass) throws {
        let window = try XCTUnwrap(self.window)
        window.frame = CGRect(origin: .zero, size: size)
        window.traitOverrides.horizontalSizeClass = width
        window.updateTraitsIfNeeded()
        window.layoutIfNeeded()
        window.rootViewController?.view.frame = window.bounds
        window.rootViewController?.view.layoutIfNeeded()
        session?.presenter.session?.view?.frame = window.bounds
        session?.presenter.session?.view?.layoutIfNeeded()
    }

    private func splitState(_ session: ExactSession) -> [String: Any]? {
        (Agent(session: session).stateSections()["window"] as? [String: Any])?["split"] as? [String: Any]
    }

    private func inactive(_ session: ExactSession, _ testId: String) throws -> Bool {
        let id = try node(session, testId).id
        let tree = try XCTUnwrap(try JSONSerialization.jsonObject(with: Data(session.agent(#"{"op":"tree"}"#).utf8)) as? [String: Any])
        let rows = try XCTUnwrap(tree["nodes"] as? [[String: Any]])
        return rows.first { ($0["id"] as? NSNumber)?.uint32Value == id }?["inactive"] as? Bool == true
    }

    /// Wide iPad three-column layout: `.tripleColumn` style before first frame, numeric primary &
    /// supplementary widths, middle placeholder, persistent row selection in BOTH leading columns,
    /// in-place detail swap, detail push & Back, and `window.split` observation.
    func testWideThreeColumnsShowSideBySideWithWidthsAndSelection() throws {
        guard let scene = hostedWindowScene() else {
            throw missing("scene", "triple-column split needs a window scene")
        }
        let session = try boot(in: scene, size: CGSize(width: 1366, height: 1024), width: .regular)
        let nav = session.presenter.navigationHost, agent = Agent(session: session)
        let columns = try split(session)

        XCTAssertTrue(columns.triple, "asking root with asking middle installs a triple split before first frame")
        XCTAssertEqual(columns.controller.style, .tripleColumn)
        XCTAssertNotNil(columns.supplementary)
        XCTAssertFalse(columns.controller.isCollapsed)
        XCTAssertEqual(columns.controller.preferredPrimaryColumnWidth, 260, "root numeric navigationSplit sets primary width")
        XCTAssertEqual(splitState(session)?["style"] as? String, "triple")

        let dashPlaceholder = try node(session, "dash-placeholder")
        until("root placeholder shown at root") {
            columns.empty.shown && dashPlaceholder.window != nil && !dashPlaceholder.isHidden
        }

        // Select HVAC work list (middle column)
        try tap(session, "area-hvac")
        until("HVAC sits in supplementary column") {
            columns.supplementaryRoutes.count == 1 && columns.detailRoutes.isEmpty
                && has(session, "route-work-hvac") && !agent.nativeInFlight()
        }
        let hvacRow = try node(session, "area-hvac").id
        XCTAssertEqual(columns.controller.preferredSupplementaryColumnWidth, 300, "middle numeric navigationSplit sets supplementary width")
        XCTAssertEqual(columns.sidebarRow, hvacRow, "primary sidebar highlights chosen area")
        let workPlaceholder = try node(session, "work-placeholder-hvac")
        until("middle route placeholder shown in empty detail") {
            columns.empty.shown && workPlaceholder.window != nil && !workPlaceholder.isHidden
        }

        // Open Order 1 in detail column
        try tap(session, "order-hvac-1")
        until("Order 1 sits in secondary column beside HVAC") {
            columns.supplementaryRoutes.count == 1 && columns.detailRoutes.count == 1
                && has(session, "route-detail-hvac-1") && !columns.empty.shown && !agent.nativeInFlight()
        }
        let order1Row = try node(session, "order-hvac-1").id
        XCTAssertEqual(columns.sidebarRow, hvacRow)
        XCTAssertEqual(columns.supplementaryRow, order1Row, "supplementary list highlights chosen order")
        XCTAssertEqual(columns.shown.count, 3)
        XCTAssertNil(nav.restDifference)

        if columns.controller.displayMode == .twoBesideSecondary {
            XCTAssertFalse(try inactive(session, "area-hvac"), "primary live in twoBesideSecondary")
            XCTAssertFalse(try inactive(session, "order-hvac-1"), "supplementary live in twoBesideSecondary")
            XCTAssertFalse(try inactive(session, "open-notes"), "secondary live in twoBesideSecondary")
        }

        let obs = try XCTUnwrap(splitState(session))
        XCTAssertEqual((obs["list"] as? [String])?.count, 1)
        XCTAssertEqual((obs["supplementary"] as? [String])?.count, 1)
        XCTAssertEqual((obs["detail"] as? [String])?.count, 1)
        XCTAssertEqual(obs["row"] as? Int, Int(hvacRow))
        XCTAssertEqual(obs["supplementaryRow"] as? Int, Int(order1Row))

        // Swap detail to Order 2 via link, then Order 3 via press action
        try tap(session, "order-hvac-2")
        until("Order 2 replaces Order 1 in place") {
            columns.detailRoutes.count == 1 && has(session, "route-detail-hvac-2") && !agent.nativeInFlight()
        }
        let order2Row = try node(session, "order-hvac-2").id
        XCTAssertEqual(columns.supplementaryRow, order2Row)

        try tap(session, "order-hvac-3")
        until("Order 3 opened via press action") {
            columns.detailRoutes.count == 1 && has(session, "route-detail-hvac-3") && !agent.nativeInFlight()
        }
        let order3Row = try node(session, "order-hvac-3").id
        XCTAssertEqual(columns.supplementaryRow, order3Row, "press-opened detail highlights its supplementary row")

        // Push Notes inside detail column, verify Back pops Notes and expanded detail root has no Back
        try tap(session, "open-notes")
        until("Notes pushed inside secondary column") {
            columns.detailRoutes.count == 2 && has(session, "route-notes-3") && !agent.nativeInFlight()
        }
        XCTAssertEqual(columns.supplementaryRow, order3Row, "pushed detail child keeps base row highlighted")
        XCTAssertNil(agent.back()["error"], "agent back pops pushed detail child")
        until("Back returned to Order 3") {
            columns.detailRoutes.count == 1 && has(session, "route-detail-hvac-3") && !has(session, "route-notes-3") && !agent.nativeInFlight()
        }
        XCTAssertNotNil(agent.back()["error"], "expanded detail root has no Back button")
        XCTAssertNil(nav.restDifference)
    }

    /// Portrait medium width (iPad portrait): UIKit shows supplementary beside secondary (`.oneBesideSecondary`),
    /// hiding primary; showing primary enters overlay (`.twoOverSecondary`/`.twoDisplaceSecondary`) making secondary
    /// inert; selecting a detail closes the overlay via D14 reveal.
    func testMediumPortraitVisibilityAndOverlayReveal() throws {
        guard let scene = hostedWindowScene() else {
            throw missing("scene", "triple-column portrait check needs a window scene")
        }
        let session = try boot(in: scene, size: CGSize(width: 1366, height: 1024), width: .regular)
        let nav = session.presenter.navigationHost, agent = Agent(session: session)
        let columns = try split(session)

        // Open HVAC work list and Order 1 first
        try tap(session, "area-hvac")
        until("HVAC open") { columns.supplementaryRoutes.count == 1 && !columns.overlaysDetail && !agent.nativeInFlight() }
        try tap(session, "order-hvac-1")
        until("Order 1 open") { columns.detailRoutes.count == 1 && !agent.nativeInFlight() }

        // Resize to medium width where 260 + 300 + detail cannot all tile, so UIKit chooses `.oneBesideSecondary`
        try resize(CGSize(width: 820, height: 1180), .regular)
        until("medium width settled in oneBesideSecondary") {
            !columns.controller.isCollapsed && columns.controller.displayMode == .oneBesideSecondary
                && columns.atRest && !agent.nativeInFlight()
        }
        XCTAssertTrue(try inactive(session, "area-hvac"), "hidden primary is inactive in oneBesideSecondary")
        XCTAssertFalse(try inactive(session, "order-hvac-1"), "supplementary is live in oneBesideSecondary")
        XCTAssertFalse(try inactive(session, "open-notes"), "secondary is live in oneBesideSecondary")

        // Reveal primary over detail -> `.twoOverSecondary` or `.twoDisplaceSecondary`
        columns.controller.show(.primary)
        until("primary overlay active") {
            columns.overlaysDetail && columns.atRest && !agent.nativeInFlight()
        }
        XCTAssertFalse(try inactive(session, "area-hvac"), "primary is live while overlaid")
        XCTAssertTrue(try inactive(session, "open-notes"), "secondary is inert under overlay")

        // Tapping another area in the live primary overlay switches supplementary and dismisses overlay
        try tap(session, "area-plumbing")
        until("overlay dismissed and Plumbing live in supplementary") {
            has(session, "route-work-plumbing") && !columns.overlaysDetail && columns.atRest && !agent.nativeInFlight()
        }
        XCTAssertEqual(columns.controller.displayMode, .oneBesideSecondary)
        XCTAssertTrue(try inactive(session, "area-plumbing"), "primary hidden again after reveal")
        XCTAssertFalse(try inactive(session, "order-plumbing-1"), "Plumbing supplementary is live after reveal")
        XCTAssertNil(nav.restDifference)
    }

    /// Compact width (iPhone): full three-level push/pop stack (Dashboard -> Work -> Detail -> Notes)
    /// and Back across all 3 levels cleanly back to Dashboard, then expanding to wide.
    func testCompactCollapsesToThreeLevelStackWithFullBack() throws {
        guard let scene = hostedWindowScene() else {
            throw missing("scene", "compact triple-column test needs a window scene")
        }
        let session = try boot(in: scene, size: CGSize(width: 393, height: 852), width: .compact)
        let nav = session.presenter.navigationHost, agent = Agent(session: session)
        let columns = try split(session)

        XCTAssertTrue(columns.triple)
        XCTAssertTrue(columns.controller.isCollapsed)
        XCTAssertFalse(columns.nested)
        XCTAssertEqual(columns.shown.count, 1)

        // Level 1 -> 2: Dashboard pushes Work List (supplementary)
        try tap(session, "area-hvac")
        until("Work pushed onto collapsed stack") {
            columns.supplementaryNested && !columns.detailNested && columns.shown.count == 2
                && has(session, "route-work-hvac") && !agent.nativeInFlight()
        }

        // Level 2 -> 3: Work List pushes Order 1 (secondary)
        try tap(session, "order-hvac-1")
        until("Order 1 pushed onto collapsed stack") {
            columns.supplementaryNested && columns.detailNested && columns.shown.count == 3
                && has(session, "route-detail-hvac-1") && !agent.nativeInFlight()
        }

        // Level 3 -> 4: Order 1 pushes Notes inside secondary
        try tap(session, "open-notes")
        until("Notes pushed inside secondary") {
            columns.detailRoutes.count == 2 && columns.shown.count == 4
                && has(session, "route-notes-1") && !agent.nativeInFlight()
        }

        // Back 4 -> 3 (Notes -> Order 1)
        XCTAssertNil(agent.back()["error"])
        until("Back from Notes to Order 1") {
            columns.detailRoutes.count == 1 && columns.shown.count == 3
                && !has(session, "route-notes-1") && !agent.nativeInFlight()
        }

        // Back 3 -> 2 (Order 1 -> Work, via UIKit pop of N2 off N0; Order 1 declares Back)
        columns.list.popViewController(animated: true)
        until("Back from Order 1 to Work") {
            columns.supplementaryNested && !columns.detailNested && columns.shown.count == 2
                && !has(session, "route-detail-hvac-1") && !agent.nativeInFlight()
        }
        XCTAssertEqual(try node(session, "work-backs-count").props["text"], "workBacks:0")

        // Back 2 -> 1 (Work -> Dashboard, via UIKit pop of N1 off N0; Work declares Back)
        columns.list.popViewController(animated: true)
        until("Back from Work to Dashboard") {
            !columns.nested && columns.shown.count == 1
                && !has(session, "route-work-hvac") && !agent.nativeInFlight()
        }
        XCTAssertTrue(columns.kept.isEmpty)
        XCTAssertNil(nav.restDifference)

        // Expand back to wide -> Dashboard + empty supplementary + dash-placeholder
        try resize(CGSize(width: 1366, height: 1024), .regular)
        until("expanded cleanly at root") {
            !columns.controller.isCollapsed && columns.atRest && columns.empty.shown && !agent.nativeInFlight()
        }
        XCTAssertNil(nav.restDifference)
    }

    /// LLP 1127 D11/D12: with default `navigationSplitRestore="auto"` and routes that declare no Back,
    /// popping Detail to Work and Work to Dashboard while collapsed keeps both routes behind UIKit
    /// and restores all three columns on expansion.
    func testCompactRestoreAutoKeepsTrailingColumnsAndRestoresOnExpand() throws {
        guard let scene = hostedWindowScene() else {
            throw missing("scene", "restore-auto triple-column test needs a window scene")
        }
        let session = try boot(in: scene, size: CGSize(width: 393, height: 852), width: .compact)
        let nav = session.presenter.navigationHost, agent = Agent(session: session)
        let columns = try split(session)

        // Turn off authored Back controls on Work and Detail so UIKit's pop keeps them under restore="auto".
        try tap(session, "toggle-work-back")
        try tap(session, "toggle-detail-back")
        until("authored Back controls disabled") {
            (try? node(session, "flags-status").props["text"]) == "flags:0:0" && !agent.nativeInFlight()
        }

        try tap(session, "area-hvac")
        until("Work pushed") { columns.supplementaryNested && columns.shown.count == 2 && !agent.nativeInFlight() }
        try tap(session, "order-hvac-1")
        until("Order 1 pushed") { columns.detailNested && columns.shown.count == 3 && !agent.nativeInFlight() }
        let work = try XCTUnwrap(columns.supplementaryRoutes.first)
        let detail = try XCTUnwrap(columns.detailRoutes.first)

        // Pop N2 off N0 -> Work shows live, Order 1 is kept hidden behind it
        columns.list.popViewController(animated: true)
        until("Work on top with Order 1 kept") {
            columns.supplementaryNested && !columns.detailNested && columns.kept.count == 1 && !agent.nativeInFlight()
        }
        XCTAssertTrue(columns.kept.first === detail)
        XCTAssertEqual(nav.selectedKey, detail.key, "router keeps Order 1")
        XCTAssertFalse(try inactive(session, "order-hvac-1"), "Work is live")
        XCTAssertTrue(try inactive(session, "open-notes"), "kept Order 1 is inactive")
        XCTAssertNil(nav.restDifference)

        // Pop N1 off N0 -> Dashboard shows live, both Work and Order 1 kept hidden
        columns.list.popViewController(animated: true)
        until("Dashboard on top with Work and Order 1 kept") {
            !columns.nested && columns.kept.count == 2 && !agent.nativeInFlight()
        }
        XCTAssertTrue(columns.kept.contains { $0 === work })
        XCTAssertTrue(columns.kept.contains { $0 === detail })
        XCTAssertEqual(nav.selectedKey, detail.key, "router still keeps Order 1")
        XCTAssertFalse(try inactive(session, "area-hvac"), "Dashboard is live")
        XCTAssertTrue(try inactive(session, "order-hvac-1"), "kept Work is inactive")
        XCTAssertNil(nav.restDifference)

        // Expand back to wide -> all 3 columns restore intact
        try resize(CGSize(width: 1366, height: 1024), .regular)
        until("expanded restores all three columns") {
            !columns.controller.isCollapsed && columns.atRest && columns.kept.isEmpty
                && columns.supplementaryRoutes.first === work && columns.detailRoutes.first === detail
                && !agent.nativeInFlight()
        }
        XCTAssertEqual(columns.shown.count, 3)
        XCTAssertNil(nav.restDifference)
    }

    /// LLP 1127 D4: collapsing when a middle route is selected with no detail lands on `.supplementary`
    /// (showing Work List), never on the empty detail pane.
    func testCollapseFromMiddleOnlyLandsOnSupplementaryNotEmptyDetail() throws {
        guard let scene = hostedWindowScene() else {
            throw missing("scene", "collapse-to-supplementary test needs a window scene")
        }
        let session = try boot(in: scene, size: CGSize(width: 1366, height: 1024), width: .regular)
        let nav = session.presenter.navigationHost, agent = Agent(session: session)
        let columns = try split(session)

        try tap(session, "area-hvac")
        until("HVAC open with empty detail") {
            columns.supplementaryRoutes.count == 1 && columns.detailRoutes.isEmpty && !agent.nativeInFlight()
        }

        try resize(CGSize(width: 393, height: 852), .compact)
        until("collapsed lands on supplementary column") {
            columns.controller.isCollapsed && columns.atRest && columns.supplementaryNested && !columns.detailNested
                && !agent.nativeInFlight()
        }
        XCTAssertEqual(columns.shown.count, 2, "Dashboard -> Work List, never empty detail")
        XCTAssertTrue(columns.front === columns.supplementary)
        XCTAssertNil(nav.restDifference)

        try resize(CGSize(width: 1366, height: 1024), .regular)
        until("expanded restores Work beside placeholder") {
            !columns.controller.isCollapsed && columns.atRest && columns.empty.shown
                && columns.supplementaryRoutes.count == 1 && !agent.nativeInFlight()
        }
        XCTAssertNil(nav.restDifference)
    }

    /// A sidebar destination without a middle column (Settings) sits in `.secondary` with an empty
    /// `.supplementary`, skips `.supplementary` on collapse so Back goes directly to Dashboard, and
    /// resets `preferredSupplementaryColumnWidth` to automatic.
    func testDirectSidebarDestinationWithoutMiddleSkipsSupplementary() throws {
        guard let scene = hostedWindowScene() else {
            throw missing("scene", "non-middle destination test needs a window scene")
        }
        let session = try boot(in: scene, size: CGSize(width: 1366, height: 1024), width: .regular)
        let nav = session.presenter.navigationHost, agent = Agent(session: session)
        let columns = try split(session)

        // Visit HVAC first (sets preferredSupplementaryColumnWidth = 300), then switch to Settings
        try tap(session, "area-hvac")
        until("HVAC open") { columns.supplementaryRoutes.count == 1 && !agent.nativeInFlight() }
        XCTAssertEqual(columns.controller.preferredSupplementaryColumnWidth, 300)

        try tap(session, "area-settings")
        until("Settings in secondary with empty supplementary") {
            columns.supplementaryRoutes.isEmpty && columns.detailRoutes.count == 1
                && has(session, "route-settings") && !agent.nativeInFlight()
        }
        XCTAssertEqual(columns.controller.preferredSupplementaryColumnWidth, UISplitViewController.automaticDimension,
                       "leaving a numeric-width middle route resets supplementary preferred width")

        // Collapse -> N0 holds [Dashboard, N2(Settings)] directly, skipping N1
        try resize(CGSize(width: 393, height: 852), .compact)
        until("collapsed Settings skips supplementary") {
            columns.controller.isCollapsed && columns.atRest && !columns.supplementaryNested
                && columns.detailNested && columns.shown.count == 2 && !agent.nativeInFlight()
        }

        // Back from Settings goes straight to Dashboard
        columns.list.popViewController(animated: true)
        until("Back from Settings lands directly on Dashboard") {
            !columns.nested && columns.atRest && columns.shown.count == 1
                && !has(session, "route-settings") && !agent.nativeInFlight()
        }
        XCTAssertNil(nav.restDifference)

        // Open Settings directly while collapsed -> skips N1 again
        try tap(session, "area-settings")
        until("collapsed tap on Settings pushes directly without supplementary") {
            !columns.supplementaryNested && columns.detailNested && columns.shown.count == 2
                && has(session, "route-settings") && !agent.nativeInFlight()
        }
        XCTAssertNil(nav.restDifference)
    }

    /// Refused Back on collapsed detail restores detail, and modal sheets present over a triple split
    /// marking underlying columns inert until dismissed.
    func testRefusedBackAndModalOverTripleSplit() throws {
        guard let scene = hostedWindowScene() else {
            throw missing("scene", "refused Back and modal triple-split test needs a window scene")
        }
        let session = try boot(in: scene, size: CGSize(width: 393, height: 852), width: .compact)
        let nav = session.presenter.navigationHost, agent = Agent(session: session)
        let columns = try split(session)

        try tap(session, "area-hvac")
        until("Work pushed") { columns.supplementaryNested && !agent.nativeInFlight() }
        try tap(session, "order-hvac-1")
        until("Order 1 pushed") { columns.detailNested && has(session, "route-detail-hvac-1") && !agent.nativeInFlight() }
        try tap(session, "detail-toggle-refuse")
        until("refuse armed") { !agent.nativeInFlight() }

        columns.list.popViewController(animated: true)
        until("pop began") { !columns.detailNested || (try? node(session, "detail-backs-count").props["text"]) == "detailBacks:1" }
        until("refused Back restores Order 1") {
            columns.detailNested && columns.shown.count == 3 && has(session, "route-detail-hvac-1")
                && (try? node(session, "detail-backs-count").props["text"]) == "detailBacks:1" && !agent.nativeInFlight()
        }
        XCTAssertNil(nav.restDifference)

        // Expand and present modal edit sheet over the triple split
        try resize(CGSize(width: 1366, height: 1024), .regular)
        until("expanded") { !columns.controller.isCollapsed && columns.atRest && !agent.nativeInFlight() }
        try tap(session, "open-edit")
        until("edit modal presented over triple split") {
            has(session, "route-edit-1") && nav.modalNavigation != nil && !agent.nativeInFlight()
        }
        XCTAssertTrue(try inactive(session, "area-hvac"), "primary inert under modal")
        XCTAssertTrue(try inactive(session, "order-hvac-1"), "supplementary inert under modal")
        XCTAssertTrue(try inactive(session, "open-notes"), "secondary inert under modal")

        try tap(session, "close-edit")
        until("edit modal dismissed") {
            !has(session, "route-edit-1") && nav.modalNavigation == nil && !agent.nativeInFlight()
        }
        XCTAssertFalse(try inactive(session, "open-notes"), "secondary live again after modal dismissal")
        XCTAssertNil(nav.restDifference)
    }

    /// LLP 1127 D23: collapsing a triple split mid-animated-pop inside `.secondary` finishes the
    /// column transition cleanly without crashing and dispatches Back once.
    func testCollapseDuringDetailPopFinishesCleanly() throws {
        guard let scene = hostedWindowScene() else {
            throw missing("scene", "D23 collapse during detail pop needs a window scene")
        }
        let session = try boot(in: scene, size: CGSize(width: 1366, height: 1024), width: .regular)
        let nav = session.presenter.navigationHost, agent = Agent(session: session)
        let columns = try split(session)

        try tap(session, "area-hvac")
        until("Work open") { columns.supplementaryRoutes.count == 1 && !agent.nativeInFlight() }
        try tap(session, "order-hvac-1")
        until("Order 1 open") { columns.detailRoutes.count == 1 && !agent.nativeInFlight() }
        try tap(session, "open-notes")
        until("Notes pushed") { columns.detailRoutes.count == 2 && has(session, "route-notes-1") && !agent.nativeInFlight() }

        let detail = try XCTUnwrap(columns.detail.viewControllers.first)
        columns.detail.popViewController(animated: true)
        until("detail pop began") { detail.viewIfLoaded?.window != nil }
        XCTAssertNotNil(NavigationHost.pushOrPop(on: columns.detail))

        try resize(CGSize(width: 393, height: 852), .compact)
        XCTAssertNil(NavigationHost.pushOrPop(on: columns.detail), "D23 finished detail pop at collapse question")
        until("collapsed settled at Order 1") {
            columns.controller.isCollapsed && columns.atRest && !nav.splitRest.owed
                && columns.detailRoutes.count == 1 && columns.shown.count == 3
                && !has(session, "route-notes-1") && !agent.nativeInFlight()
        }
        XCTAssertNil(nav.restDifference)
    }
}

#endif
