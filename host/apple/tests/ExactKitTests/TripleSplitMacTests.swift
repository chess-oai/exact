// @ref LLP 1127 D1, LLP 1115.002 D4 — three-column AppKit NSSplitViewController
// projection on macOS: primary (root) + supplementary content list (middle) +
// detail pane, non-middle fallback, in-place detail updates, 3-level Back and
// refused Back, modal sheets and full-screen covers, authored literal widths,
// second-divider tracking separator toolbar layout, wide inspector vs narrow
// sheet fallback, and Tab key-view loop across all three panes.
#if os(macOS)
import AppKit
import XCTest
@testable import ExactKit
@testable import ExactNavigation

final class TripleSplitMacTests: XCTestCase {
    private var window: NSWindow?
    private var session: ExactSession?

    override func tearDown() {
        window?.close(); window = nil
        session?.destroy(); session = nil
    }

    private func appSource(dashSplit: String = "split", workSplit: String = "split") -> String {
        """
        routes nav
          dash "/"
            work "/work"
            item "/work/:id"
            notes "/work/:id/notes"
            settings "/settings"
            edit "/edit"
            photo "/photo"
            info "/info"

        component App
          state filterClicks = 0
          state editClicks = 0
          state lockDetailBack = false
          state lockWorkBack = false
          state query = ""
          state dashInput = ""
          state detailInput = ""
          state geometry = "unread"
          action follow(url: string)
            if url == "/work" || url == "/settings"
              nav = push(go(nav, "/"), url)
            else
              nav = go(nav, url)
          action back
            nav = back(nav)
          action openNotes(id: string)
            nav = push(nav, path("notes", id))
          action openEdit
            nav = push(nav, "/edit")
          action openPhoto
            nav = push(nav, "/photo")
          action openInfo
            nav = push(nav, "/info")
          action bumpFilter
            filterClicks = filterClicks + 1
          action bumpEdit
            editClicks = editClicks + 1
          action toggleDetailLock
            lockDetailBack = !lockDetailBack
          action toggleWorkLock
            lockWorkBack = !lockWorkBack
          action setQuery(v: string)
            query = v
          action setDashInput(v: string)
            dashInput = v
          action setDetailInput(v: string)
            detailInput = v
          action readGeometry
            let f = frame("work-list-card")
            let hit = match elementFromPoint(f.x + 10, f.y + 10) { case some(id) => id, case none => "none" }
            geometry = `${f.x},${f.width},${hit}`
          view
            main navigationKey=`${top(nav).id}` navigationBack="back" navigate=follow testId="app"
              width="100%" height="100%" display="flex" flex-direction="column"
              for e in stack(nav) key=e.id
                if e.name == "dash"
                  column navigationKey=`${e.id}` navigationSplit="\(dashSplit)" position="absolute" inset=0 display="flex" flex-direction="column" testId="route-dash"
                    header display="flex" align-items="center"
                      text "Dashboard" role="heading" aria-level=1 flex=1 testId="title-dash"
                    input value=dashInput input=setDashInput placeholder="Dash" testId="dash-input"
                    list testId="dash-list" flex=1 min-height=0
                      link href="/work" testId="row-work"
                        text "Work Orders"
                      link href="/settings" testId="row-settings"
                        text "Settings"
                else if e.name == "work"
                  column navigationKey=`${e.id}` navigationSplit="\(workSplit)" position="absolute" inset=0 display="flex" flex-direction="column" testId="route-work"
                    header display="flex" align-items="center"
                      button id="back" disabled=lockWorkBack press=back aria-label="Back" testId="work-back"
                        text "Back"
                      text "Work Orders" role="heading" aria-level=1 flex=1 testId="title-work"
                      button press=bumpFilter aria-label="Filter" testId="work-filter"
                        image "symbol:line.3.horizontal.decrease"
                    input value=query input=setQuery placeholder="Filter work" testId="work-input"
                    box id="work-list-card" width=120 height=30 testId="work-card"
                      text `Filter:${filterClicks}` testId="filter-count"
                    button press=toggleWorkLock testId="toggle-work-lock"
                      text "Lock Work Back"
                    list testId="work-list" flex=1 min-height=0
                      for id in ["1", "2", "3"] key=id
                        link href=path("item", id) testId=`work-${id}`
                          text `Work #${id}`
                else if e.name == "item"
                  column navigationKey=`${e.id}` position="absolute" inset=0 display="flex" flex-direction="column" testId=`route-item-${e.params.id}`
                    header display="flex" align-items="center"
                      button id="back" disabled=lockDetailBack press=back aria-label="Back" testId=`item-back-${e.params.id}`
                        text "Back"
                      text `Work #${e.params.id}` role="heading" aria-level=2 flex=1 testId=`title-item-${e.params.id}`
                      button press=bumpEdit aria-label="Edit" testId=`item-edit-${e.params.id}`
                        image "symbol:pencil"
                    input value=detailInput input=setDetailInput placeholder="Detail" testId=`detail-input-${e.params.id}`
                    text `Detail ${e.params.id} edits:${editClicks} geom:${geometry}` testId=`detail-body-${e.params.id}`
                    button press=openNotes(e.params.id) testId=`open-notes-${e.params.id}`
                      text "Notes"
                    button press=openEdit testId="open-edit"
                      text "Modal Edit"
                    button press=openPhoto testId="open-photo"
                      text "Fullscreen Photo"
                    button press=openInfo testId="open-info"
                      text "Inspector"
                    button press=toggleDetailLock testId="toggle-detail-lock"
                      text "Lock Detail Back"
                    button press=readGeometry testId="read-geometry"
                      text "Read Geometry"
                else if e.name == "notes"
                  column navigationKey=`${e.id}` position="absolute" inset=0 display="flex" flex-direction="column" testId="route-notes"
                    header display="flex" align-items="center"
                      text `Notes ${e.params.id}` role="heading" aria-level=2 flex=1
                    text "Nested notes inside detail" testId="notes-body"
                else if e.name == "settings"
                  column navigationKey=`${e.id}` position="absolute" inset=0 display="flex" flex-direction="column" testId="route-settings"
                    header display="flex" align-items="center"
                      text "Settings" role="heading" aria-level=2 flex=1 testId="title-settings"
                    text "Direct sidebar destination" testId="settings-body"
                else if e.name == "edit"
                  column navigationKey=`${e.id}` navigationPresentation="modal" position="absolute" inset=0 display="flex" flex-direction="column" testId="route-edit"
                    header display="flex" align-items="center"
                      button id="back" press=back testId="edit-cancel"
                        text "Cancel"
                      text "Edit Work Order" role="heading"
                    text "Modal sheet body"
                else if e.name == "photo"
                  column navigationKey=`${e.id}` navigationPresentation="fullscreen" position="absolute" inset=0 display="flex" flex-direction="column" testId="route-photo"
                    header display="flex" align-items="center"
                      button id="back" press=back testId="photo-close"
                        text "Close"
                      text "Photo" role="heading"
                    text "Fullscreen photo" testId="photo-body"
                else if e.name == "info"
                  column navigationKey=`${e.id}` navigationPresentation="modal" navigationInspector=true position="absolute" inset=0 display="flex" flex-direction="column" testId="route-info"
                    header display="flex" align-items="center"
                      button id="back" press=back testId="info-close"
                        text "Close"
                      text "Inspector" role="heading"
                    text "Work order inspector" testId="info-body"
        """
    }

    private func boot(source: String? = nil, size: CGSize = CGSize(width: 1100, height: 600),
                      unified: Bool = true, autosave: String? = nil) throws -> (ExactSession, ExactSidebarController, NSWindow) {
        _ = NSApplication.shared
        let dir = URL(fileURLWithPath: FileManager.default.currentDirectoryPath)
            .appendingPathComponent("../../target/triple-split-test-" + UUID().uuidString).standardizedFileURL
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }
        let contract = dir.appendingPathComponent("app.contract"), plan = dir.appendingPathComponent("app.plan")
        try (source ?? appSource()).write(to: contract, atomically: true, encoding: .utf8)
        let compiler = Process(), said = Pipe()
        compiler.executableURL = URL(fileURLWithPath: try XCTUnwrap(ProcessInfo.processInfo.environment["EXACT_CONTRACT"]))
        compiler.arguments = ["build", contract.path, "-o", plan.path]
        compiler.standardError = said
        try compiler.run(); compiler.waitUntilExit()
        XCTAssertEqual(compiler.terminationStatus, 0, String(decoding: said.fileHandleForReading.readDataToEndOfFile(), as: UTF8.self))
        let session = ExactApp.shared.makeSession(label: "triple-split-" + UUID().uuidString)
        self.session = session
        XCTAssertNil(session.boot(plan: try Data(contentsOf: plan), size: size).error)
        let view = ExactView(session: session)
        let window = NSWindow(contentRect: NSRect(origin: .zero, size: size),
                              styleMask: [.titled, .closable, .resizable, .fullSizeContentView],
                              backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        self.window = window
        window.contentView = NSView(frame: NSRect(origin: .zero, size: size))
        let columns = ExactSidebarController(view: view, autosaveName: autosave, minimumPageWidth: 320, sidebar: false)
        columns.install(in: window)
        window.setContentSize(size)
        XCTAssertTrue(view.attachWindowToolbar(to: window))
        if unified { window.toolbarStyle = .unified }
        window.layoutIfNeeded()
        settle("split active") { session.presenter.navigationHost.split.active }
        return (session, columns, window)
    }

    private func node(_ testId: String) throws -> NodeView {
        try XCTUnwrap(session?.presenter.views.values.first { $0.props["testId"] == testId }, testId)
    }

    private func view(_ testId: String) -> NodeView? {
        session?.presenter.views.values.first { $0.props["testId"] == testId }
    }

    private func settle(_ what: String, until done: () -> Bool) {
        guard let session else { return XCTFail("\(what): no session") }
        waitFor(what) { session.presenter.settlePump(); session.drainFill(); return done() }
    }

    private func press(_ testId: String) throws {
        let session = try XCTUnwrap(self.session)
        session.presenter.press(try node(testId).id)
    }

    /// Dashboard > Work List > Work Detail projects into three adjacent AppKit panes with live
    /// runner visibility, hit testing, table selections, and agent split state.
    func testDashboardWorkListWorkDetailThreeColumnProjection() throws {
        let (session, columns, window) = try boot()
        let split = session.presenter.navigationHost.split

        // Root alone: 2 split items (primary + empty detail), no middle column yet.
        XCTAssertEqual(split.shown?.triple, true)
        XCTAssertNil(split.shown?.middle)
        XCTAssertNil(columns.middleItem)
        XCTAssertEqual(columns.splitViewItems.count, 2)
        XCTAssertEqual(columns.listDivider, 0)
        XCTAssertEqual(columns.detail.saysNothing, SplitDetail.noSelection)

        // Push Work List: middle column mounts as an AppKit contentList item beside Dashboard and empty detail.
        try press("row-work")
        settle("middle column mounts") { columns.middleItem != nil && self.view("route-work") != nil }
        window.layoutIfNeeded()
        let dash = try node("route-dash"), work = try node("route-work")
        XCTAssertEqual(columns.splitViewItems.count, 3)
        XCTAssertEqual(columns.middleItem?.behavior, .contentList)
        XCTAssertEqual(columns.listDivider, 1)
        XCTAssertTrue(work.isDescendant(of: columns.middlePane))
        XCTAssertFalse(dash.isHidden); XCTAssertFalse(dash.routeInert)
        XCTAssertFalse(work.isHidden); XCTAssertFalse(work.routeInert)
        XCTAssertEqual(columns.detail.saysNothing, SplitDetail.noSelection)
        XCTAssertEqual(window.title, "Work Orders")

        // Push Work Detail #1: all 3 columns live side by side with non-overlapping frames.
        try press("work-1")
        settle("detail mounts in column 2") { self.view("route-item-1") != nil && split.shown?.detail?.props["testId"] == "route-item-1" }
        window.layoutIfNeeded()
        let item1 = try node("route-item-1")
        XCTAssertEqual(columns.splitViewItems.count, 3)
        XCTAssertTrue(work.isDescendant(of: columns.middlePane))
        XCTAssertTrue(item1.isDescendant(of: columns.detailPane))
        XCTAssertFalse(dash.isHidden); XCTAssertFalse(dash.routeInert)
        XCTAssertFalse(work.isHidden); XCTAssertFalse(work.routeInert)
        XCTAssertFalse(item1.isHidden); XCTAssertFalse(item1.routeInert)
        XCTAssertNil(columns.detail.saysNothing)

        let arranged = columns.splitView.arrangedSubviews
        XCTAssertEqual(arranged.count, 3)
        let f0 = arranged[0].convert(arranged[0].bounds, to: nil)
        let f1 = arranged[1].convert(arranged[1].bounds, to: nil)
        let f2 = arranged[2].convert(arranged[2].bounds, to: nil)
        XCTAssertGreaterThan(f0.width, 140)
        XCTAssertGreaterThanOrEqual(f1.width, ExactSidebarController.listMinimum - 0.5)
        XCTAssertGreaterThanOrEqual(f2.width, ExactSidebarController.detailMinimum - 0.5)
        XCTAssertLessThanOrEqual(f0.maxX, f1.minX + 0.5)
        XCTAssertLessThanOrEqual(f1.maxX, f2.minX + 0.5)

        // Runner sees all three panes as live (agent tree + elementFromPoint in middle pane + accessibility tree).
        try press("read-geometry")
        settle("geometry read") { (self.view("detail-body-1")?.drawnContent.contains("work-list-card") ?? false) }
        let agent = Agent(session: session)
        let treeText = session.agent(#"{"op":"tree"}"#)
        XCTAssertTrue(treeText.contains("row-work"), "primary column stays live in agent tree: \(treeText)")
        XCTAssertTrue(treeText.contains("work-1"), "middle column stays live in agent tree: \(treeText)")
        XCTAssertTrue(treeText.contains("open-notes-1"), "detail column stays live in agent tree: \(treeText)")
        let ax = agent.accessibilityElementsTree([:])["ax"] as? [String: Any]
        let exposed = (ax?["elements"] as? [[String: Any]] ?? []).compactMap { $0["testId"] as? String }
        XCTAssertTrue(exposed.contains("row-work"), "primary column exposed in AX tree: \(exposed)")
        XCTAssertTrue(exposed.contains("work-1"), "middle column exposed in AX tree: \(exposed)")
        XCTAssertTrue(exposed.contains("open-notes-1"), "detail column exposed in AX tree: \(exposed)")

        let state = try XCTUnwrap((agent.stateSections()["window"] as? [String: Any])?["split"] as? [String: Any])
        XCTAssertEqual(state["triple"] as? Bool, true)
        XCTAssertEqual(state["middle"] as? Int, Int(work.id))
        XCTAssertEqual(state["detail"] as? Int, Int(item1.id))
        XCTAssertGreaterThanOrEqual(try XCTUnwrap(state["middleWidth"] as? Double), Double(ExactSidebarController.listMinimum - 1))
        XCTAssertGreaterThanOrEqual(try XCTUnwrap(state["detailWidth"] as? Double), Double(ExactSidebarController.detailMinimum - 1))
    }

    /// Pushing a non-middle destination from Dashboard renders directly beside Dashboard
    /// in two columns without a spurious empty middle pane, and returning to Work List restores three columns.
    func testNonMiddleDestinationRendersBesidePrimaryWithoutSpuriousMiddlePane() throws {
        let (session, columns, window) = try boot()
        let split = session.presenter.navigationHost.split

        // Direct non-middle destination from Dashboard: 2 columns, no middle item.
        try press("row-settings")
        settle("settings mounts beside dash") { self.view("route-settings") != nil && split.shown?.detail?.props["testId"] == "route-settings" }
        window.layoutIfNeeded()
        let settings = try node("route-settings")
        XCTAssertNil(split.shown?.middle)
        XCTAssertNil(columns.middleItem)
        XCTAssertEqual(columns.splitViewItems.count, 2)
        XCTAssertEqual(columns.listDivider, 0)
        XCTAssertTrue(settings.isDescendant(of: columns.detailPane))
        XCTAssertEqual(window.title, "Settings")

        // Switch to Work List > Work Detail (3 columns), then back to Settings (2 columns).
        try press("row-work")
        settle("work mounts") { columns.middleItem != nil && self.view("route-work") != nil }
        try press("work-1")
        settle("item-1 mounts") { self.view("route-item-1") != nil }
        XCTAssertEqual(columns.splitViewItems.count, 3)
        XCTAssertEqual(columns.listDivider, 1)

        try press("row-settings")
        settle("collapses middle for non-middle route") { columns.middleItem == nil && self.view("route-settings") != nil }
        window.layoutIfNeeded()
        XCTAssertEqual(columns.splitViewItems.count, 2)
        XCTAssertEqual(columns.listDivider, 0)
        XCTAssertTrue(try node("route-settings").isDescendant(of: columns.detailPane))
    }

    /// Switching Work Detail updates column 2 in place while columns 0 and 1 stay mounted and live.
    func testSwitchingDetailUpdatesColumn2InPlaceWhileColumns0And1StayLive() throws {
        let (session, columns, window) = try boot()
        let nav = session.presenter.navigationHost

        try press("row-work")
        settle("work mounts") { columns.middleItem != nil && self.view("route-work") != nil }
        try press("work-1")
        settle("item-1 mounts") { self.view("route-item-1") != nil }
        let dash = try node("route-dash"), work = try node("route-work")

        try press("work-2")
        settle("item-2 replaces column 2") { nav.split.shown?.detail?.props["testId"] == "route-item-2" }
        window.layoutIfNeeded()
        let item2 = try node("route-item-2")
        XCTAssertTrue(try node("route-dash") === dash, "Dashboard view stays mounted in place")
        XCTAssertTrue(try node("route-work") === work, "Work List view stays mounted in place")
        XCTAssertTrue(work.isDescendant(of: columns.middlePane))
        XCTAssertTrue(item2.isDescendant(of: columns.detailPane))
        XCTAssertFalse(dash.isHidden); XCTAssertFalse(dash.routeInert)
        XCTAssertFalse(work.isHidden); XCTAssertFalse(work.routeInert)
        XCTAssertFalse(item2.isHidden); XCTAssertFalse(item2.routeInert)
        XCTAssertFalse(nav.backInToolbar, "row-selected detail has no toolbar Back")
        XCTAssertFalse(nav.canGoBack)
    }

    /// Back steps cleanly across nested detail > detail > middle > root and respects disabled Back controls.
    func testBackStepsCleanlyAcrossAllThreeLevelsIncludingRefusedBack() throws {
        let (session, columns, _) = try boot()
        let nav = session.presenter.navigationHost
        let agent = Agent(session: session)

        try press("row-work")
        settle("work mounts") { columns.middleItem != nil && self.view("route-work") != nil }
        try press("work-1")
        settle("item-1 mounts") { self.view("route-item-1") != nil }
        try press("open-notes-1")
        settle("notes mounts over item-1") { self.view("route-notes") != nil && nav.backInToolbar }

        // Level 3 -> Level 2: toolbar Back pops nested notes back to Work Detail #1.
        XCTAssertTrue(nav.canGoBack)
        XCTAssertTrue(nav.goBack())
        settle("notes popped") { self.view("route-notes") == nil && nav.split.shown?.detail?.props["testId"] == "route-item-1" }
        XCTAssertFalse(nav.canGoBack, "base detail under middle column cannot go Back via toolbar")
        XCTAssertTrue(nav.canGoForward, "popped notes stays ahead for Forward")

        // Refused Back on Work Detail leaves Work Detail mounted.
        try press("toggle-detail-lock")
        settle("detail back disabled") { self.view("item-back-1")?.disabled == true }
        let refusedDetail = agent.back()
        XCTAssertEqual(refusedDetail["back"] as? String, "route")
        XCTAssertFalse((refusedDetail["refused"] as? String ?? "").isEmpty, "disabled detail navigationBack refuses back: \(refusedDetail)")
        XCTAssertEqual(nav.split.shown?.detail?.props["testId"], "route-item-1")

        // Re-enable Back on Work Detail -> pops back to Work List with empty detail.
        try press("toggle-detail-lock")
        settle("detail back re-enabled") { self.view("item-back-1")?.disabled == false }
        let poppedDetail = agent.back()
        XCTAssertNil(poppedDetail["error"], "\(poppedDetail)")
        XCTAssertEqual(poppedDetail["refused"] as? String ?? "", "", "\(poppedDetail)")
        settle("detail cleared") { nav.split.shown?.detail == nil && columns.middleItem != nil }
        XCTAssertEqual(columns.splitViewItems.count, 3)
        XCTAssertEqual(columns.detail.saysNothing, SplitDetail.noSelection)

        // Refused Back on Work List leaves Work List mounted.
        try press("toggle-work-lock")
        settle("work back disabled") { self.view("work-back")?.disabled == true }
        let refusedWork = agent.back()
        XCTAssertEqual(refusedWork["back"] as? String, "route")
        XCTAssertFalse((refusedWork["refused"] as? String ?? "").isEmpty, "disabled middle navigationBack refuses back: \(refusedWork)")
        XCTAssertNotNil(columns.middleItem)

        // Re-enable Back on Work List -> pops back to Dashboard (2 columns).
        try press("toggle-work-lock")
        settle("work back re-enabled") { self.view("work-back")?.disabled == false }
        let poppedWork = agent.back()
        XCTAssertNil(poppedWork["error"], "\(poppedWork)")
        XCTAssertEqual(poppedWork["refused"] as? String ?? "", "", "\(poppedWork)")
        settle("middle popped to root") { columns.middleItem == nil && nav.split.shown?.middle == nil }
        XCTAssertEqual(columns.splitViewItems.count, 2)

        // At root: nothing left to go back from.
        let atRoot = agent.back()
        XCTAssertNotNil(atRoot["error"], "root has nowhere to go back: \(atRoot)")
    }

    /// Modal sheets and full-screen routes cover all three panes cleanly and restore live state on dismissal.
    func testModalSheetAndFullscreenCoverAllThreePanes() throws {
        let (session, columns, window) = try boot()
        try press("row-work")
        settle("work mounts") { columns.middleItem != nil && self.view("route-work") != nil }
        try press("work-1")
        settle("item-1 mounts") { self.view("route-item-1") != nil }
        let dash = try node("route-dash"), work = try node("route-work"), item1 = try node("route-item-1")

        // Modal sheet over 3 columns.
        try press("open-edit")
        settle("sheet attaches") { window.attachedSheet != nil && session.presenter.dialogs.routeActive }
        XCTAssertFalse(dash.isHidden); XCTAssertTrue(dash.routeInert)
        XCTAssertFalse(work.isHidden); XCTAssertTrue(work.routeInert)
        XCTAssertFalse(item1.isHidden); XCTAssertTrue(item1.routeInert)

        let dismissedSheet = Agent(session: session).back()
        XCTAssertEqual(dismissedSheet["back"] as? String, "sheet")
        XCTAssertEqual(dismissedSheet["refused"] as? String ?? "", "", "\(dismissedSheet)")
        settle("sheet dismisses") { window.attachedSheet == nil && !session.presenter.dialogs.routeActive }
        XCTAssertFalse(dash.routeInert); XCTAssertFalse(work.routeInert); XCTAssertFalse(item1.routeInert)

        // Full-screen route covers all 3 panes (LLP 1115.002 D7.6).
        try press("open-photo")
        settle("fullscreen cover shown") { columns.contentCovered && columns.routeCover?.isHidden == false && self.view("route-photo") != nil }
        window.layoutIfNeeded()
        let photo = try node("route-photo")
        XCTAssertTrue(photo.isDescendant(of: try XCTUnwrap(columns.routeCover?.pane)))
        XCTAssertEqual(photo.frame.width, columns.view.bounds.width, accuracy: 2)
        XCTAssertTrue(dash.routeInert); XCTAssertTrue(work.routeInert); XCTAssertTrue(item1.routeInert)

        let dismissedCover = Agent(session: session).back()
        XCTAssertEqual(dismissedCover["refused"] as? String ?? "", "", "\(dismissedCover)")
        settle("fullscreen dismissed") { !columns.contentCovered && self.view("route-photo") == nil }
        XCTAssertFalse(dash.routeInert); XCTAssertFalse(work.routeInert); XCTAssertFalse(item1.routeInert)
    }

    /// Authored literal widths on primary and middle columns, second-divider tracking separator in the
    /// toolbar, middle/detail toolbar button actions, and narrowing/widening bounds.
    func testAuthoredLiteralWidthsTrackingSeparatorAndToolbarActions() throws {
        let (session, columns, window) = try boot(source: appSource(dashSplit: "240", workSplit: "300"),
                                                  size: CGSize(width: 1100, height: 600), unified: true)
        try press("row-work")
        settle("work mounts") { columns.middleItem != nil && self.view("route-work") != nil }
        try press("work-1")
        settle("item-1 mounts") { self.view("route-item-1") != nil }
        window.layoutIfNeeded()
        waitFor("toolbar separator settled") { !session.presenter.toolbar.listSeparatorFitPending }

        // Authored literal widths honored on both leading columns, detail >= 320.
        XCTAssertEqual(columns.listColumnWidth, 240, accuracy: 1)
        XCTAssertEqual(columns.middleWidth, 300, accuracy: 1)
        XCTAssertGreaterThanOrEqual(columns.detailWidth, ExactSidebarController.detailMinimum - 1)
        XCTAssertEqual(columns.detailWidth, 1100 - 240 - 300 - 2 * columns.splitView.dividerThickness, accuracy: 2)

        // Middle column owns window title; tracking separator tracks divider 1 between middle and detail.
        XCTAssertEqual(window.title, "Work Orders")
        let toolbar = try XCTUnwrap(window.toolbar)
        let sepIndex = try XCTUnwrap(toolbar.items.firstIndex { $0.itemIdentifier == WindowToolbarHost.listSeparatorIdentifier })
        let tracking = try XCTUnwrap(toolbar.items[sepIndex] as? NSTrackingSeparatorToolbarItem)
        XCTAssertTrue(tracking.splitView === columns.splitView)
        XCTAssertEqual(tracking.dividerIndex, 1)

        // Work List's Filter button stands before the separator; Work Detail's Edit button stands after it.
        let filterNode = try node("work-filter"), editNode = try node("item-edit-1")
        let filterItem = try XCTUnwrap(session.presenter.toolbar.items[filterNode.id])
        let editItem = try XCTUnwrap(session.presenter.toolbar.items[editNode.id])
        let filterIdx = try XCTUnwrap(toolbar.items.firstIndex { $0 === filterItem })
        let editIdx = try XCTUnwrap(toolbar.items.firstIndex { $0 === editItem })
        XCTAssertLessThan(filterIdx, sepIndex, "middle column action precedes divider 1 separator")
        XCTAssertGreaterThan(editIdx, sepIndex, "detail column action follows divider 1 separator")

        // Activating both toolbar buttons dispatches their respective route actions.
        XCTAssertEqual(session.presenter.toolbar.activate(filterNode), true)
        XCTAssertEqual(session.presenter.toolbar.activate(editNode), true)
        settle("toolbar actions committed") {
            self.view("filter-count")?.drawnContent == "Filter:1"
                && self.view("detail-body-1")?.drawnContent.contains("edits:1") == true
        }

        // Narrowing stops at minimums (144 + 200 + 320 + dividers); widening restores authored widths.
        let minTotal = ExactSidebarController.sidebarMinimum + ExactSidebarController.listMinimum
            + ExactSidebarController.detailMinimum + 2 * columns.splitView.dividerThickness
        window.setContentSize(NSSize(width: 400, height: 600))
        window.layoutIfNeeded()
        XCTAssertGreaterThanOrEqual(window.contentLayoutRect.width, minTotal - 1)
        XCTAssertGreaterThanOrEqual(columns.listColumnWidth, ExactSidebarController.sidebarMinimum - 1)
        XCTAssertGreaterThanOrEqual(columns.middleWidth, ExactSidebarController.listMinimum - 1)
        XCTAssertGreaterThanOrEqual(columns.detailWidth, ExactSidebarController.detailMinimum - 1)

        window.setContentSize(NSSize(width: 1100, height: 600))
        window.layoutIfNeeded()
        XCTAssertEqual(columns.listColumnWidth, 240, accuracy: 1)
        XCTAssertEqual(columns.middleWidth, 300, accuracy: 1)
    }

    /// Trailing `navigationInspector` opens as a 4th column when room fits, falls back to a native
    /// sheet when narrow, and Tab key-view loop crosses all three columns in authored order.
    func testInspectorWideColumnNarrowSheetFallbackAndKeyViewLoop() throws {
        // Wide window (1200 pt): fits all 3 columns + 260 pt inspector.
        let (session, columns, window) = try boot(size: CGSize(width: 1200, height: 600))
        try press("row-work")
        settle("work mounts") { columns.middleItem != nil && self.view("route-work") != nil }
        try press("work-1")
        settle("item-1 mounts") { self.view("route-item-1") != nil }
        window.layoutIfNeeded()

        // Key-view loop includes controls across primary, middle, and detail in authored order.
        let dashInput = try node("dash-input"), workInput = try node("work-input"), detailInput = try node("detail-input-1")
        let appNode = try node("app")
        let authored = session.presenter.navigationHost.split.authored(NodeView.committed(appNode.container.subviews), in: appNode.container)
        let dashIdx = try XCTUnwrap(authored.firstIndex { $0.props["testId"] == "route-dash" })
        let workIdx = try XCTUnwrap(authored.firstIndex { $0.props["testId"] == "route-work" })
        let detailIdx = try XCTUnwrap(authored.firstIndex { $0.props["testId"] == "route-item-1" })
        XCTAssertLessThan(dashIdx, workIdx)
        XCTAssertLessThan(workIdx, detailIdx)
        XCTAssertFalse(session.presenter.navigationHost.split.holdsFocus(dashInput))
        XCTAssertTrue(session.presenter.navigationHost.split.holdsFocus(workInput))
        XCTAssertTrue(session.presenter.navigationHost.split.holdsFocus(detailInput))

        // Open inspector wide -> 4th trailing column, no sheet, all 4 columns live.
        try press("open-info")
        settle("inspector column opens wide") { columns.inspectorNode?.props["testId"] == "route-info" }
        window.layoutIfNeeded()
        let dash = try node("route-dash"), work = try node("route-work"), item1 = try node("route-item-1"), info = try node("route-info")
        XCTAssertEqual(columns.splitViewItems.count, 4)
        XCTAssertFalse(try XCTUnwrap(columns.inspectorItem).isCollapsed)
        XCTAssertFalse(session.presenter.dialogs.routeActive)
        XCTAssertNil(window.attachedSheet)
        XCTAssertFalse(dash.routeInert); XCTAssertFalse(work.routeInert)
        XCTAssertFalse(item1.routeInert); XCTAssertFalse(info.routeInert)

        columns.toggleInspector(nil)
        settle("inspector dismissed") { columns.inspectorItem == nil && self.view("route-info") == nil }
        XCTAssertEqual(columns.splitViewItems.count, 3)

        // Narrow window (800 pt < 927 pt minimum for 4 columns): inspector falls back to native modal sheet.
        window.setContentSize(NSSize(width: 800, height: 600))
        window.layoutIfNeeded()
        try press("open-info")
        settle("narrow inspector opens as modal sheet") { window.attachedSheet != nil && session.presenter.dialogs.routeActive }
        XCTAssertNil(columns.inspectorItem)
        XCTAssertEqual(columns.splitViewItems.count, 3)

        let dismissedNarrow = Agent(session: session).back()
        XCTAssertEqual(dismissedNarrow["back"] as? String, "sheet")
        XCTAssertEqual(dismissedNarrow["refused"] as? String ?? "", "", "\(dismissedNarrow)")
        settle("narrow inspector sheet dismissed") { window.attachedSheet == nil && self.view("route-info") == nil }
    }

    /// Both leading columns keep independent TableFeed selections, Command-click deselection steps
    /// back per column, dragging divider 1 persists the middle column width, and double-clicking
    /// divider 1 resets it to the authored literal width.
    func testMiddleDividerDragPersistenceDoubleClickResetAndTableSelections() throws {
        let autosave = "triple-drag-" + UUID().uuidString
        let primaryKey = "Exact Split List Width " + autosave
        let middleKey = "Exact Split Middle Width " + autosave
        defer {
            UserDefaults.standard.removeObject(forKey: primaryKey)
            UserDefaults.standard.removeObject(forKey: middleKey)
        }
        let (session, columns, window) = try boot(source: appSource(dashSplit: "240", workSplit: "300"),
                                                  size: CGSize(width: 1100, height: 600), unified: true, autosave: autosave)
        try press("row-work")
        settle("work mounts") { columns.middleItem != nil && self.view("route-work") != nil }
        try press("work-1")
        settle("item-1 mounts") { self.view("route-item-1") != nil }
        window.layoutIfNeeded()

        // Both Dashboard's and Work List's TableFeeds hold their respective selected rows.
        let dashList = try node("dash-list"), workList = try node("work-list")
        let dashFeed = try XCTUnwrap(session.presenter.tables.feeds[dashList.id])
        let workFeed = try XCTUnwrap(session.presenter.tables.feeds[workList.id])
        XCTAssertEqual(dashFeed.table.selectedRow, 0)
        XCTAssertEqual(workFeed.table.selectedRow, 0)

        try press("work-2")
        settle("item-2 mounts") { self.view("route-item-2") != nil }
        XCTAssertEqual(dashFeed.table.selectedRow, 0, "primary row stays selected when detail changes")
        XCTAssertEqual(workFeed.table.selectedRow, 1, "middle row tracks newly selected detail")

        // Drag divider 1 (+60 pt): middle width widens to 360 and persists in defaults.
        window.setFrameOrigin(NSPoint(x: -20000, y: -20000))
        window.orderFrontRegardless()
        window.layoutIfNeeded()
        func dividerPoint(at index: Int) throws -> NSPoint {
            let splitView = columns.splitView
            let before = try XCTUnwrap(splitView.arrangedSubviews.dropFirst(index).first)
            let frame = splitView.convert(before.bounds, from: before)
            let x = frame.maxX + splitView.dividerThickness / 2
            return splitView.convert(NSPoint(x: x, y: splitView.bounds.midY), to: nil)
        }
        func mouse(_ type: NSEvent.EventType, at point: NSPoint, clicks: Int = 1, time: TimeInterval, num: Int) throws -> NSEvent {
            try XCTUnwrap(NSEvent.mouseEvent(with: type, location: point, modifierFlags: [], timestamp: time,
                                             windowNumber: window.windowNumber, context: nil, eventNumber: num,
                                             clickCount: clicks, pressure: type == .leftMouseUp ? 0 : 1))
        }
        for attempt in 0..<2 {
            RunLoop.main.run(mode: .default, before: Date())
            let start = try dividerPoint(at: columns.listDivider)
            let end = NSPoint(x: start.x + 60, y: start.y)
            let now = ProcessInfo.processInfo.systemUptime, num = 4200 + attempt
            NSApp.postEvent(try mouse(.leftMouseUp, at: end, time: now + 0.02, num: num), atStart: true)
            NSApp.postEvent(try mouse(.leftMouseDragged, at: end, time: now + 0.01, num: num), atStart: true)
            window.sendEvent(try mouse(.leftMouseDown, at: start, time: now, num: num))
            window.layoutIfNeeded()
            if abs(columns.middleWidth - 360) <= 2 { break }
        }
        XCTAssertEqual(columns.middleWidth, 360, accuracy: 2)
        XCTAssertEqual(try XCTUnwrap(UserDefaults.standard.object(forKey: middleKey) as? Double), 360, accuracy: 2)
        XCTAssertNil(UserDefaults.standard.object(forKey: primaryKey), "dragging divider 1 does not persist divider 0")

        // Double-click divider 1: forgets persisted width and resets to authored 300.
        let resetPoint = try dividerPoint(at: columns.listDivider)
        let now = ProcessInfo.processInfo.systemUptime
        NSApp.postEvent(try mouse(.leftMouseUp, at: resetPoint, clicks: 2, time: now + 0.01, num: 4210), atStart: true)
        window.sendEvent(try mouse(.leftMouseDown, at: resetPoint, clicks: 2, time: now, num: 4210))
        window.layoutIfNeeded()
        XCTAssertNil(UserDefaults.standard.object(forKey: middleKey))
        XCTAssertEqual(columns.middleWidth, 300, accuracy: 1)

        // Deselecting middle list closes detail only; deselecting primary list closes middle back to root.
        session.presenter.navigationHost.split.deselected(workList.id)
        settle("deselect work list closes detail") { session.presenter.navigationHost.split.shown?.detail == nil && columns.middleItem != nil }
        XCTAssertEqual(columns.splitViewItems.count, 3)

        session.presenter.navigationHost.split.deselected(dashList.id)
        settle("deselect dash list closes middle") { columns.middleItem == nil && session.presenter.navigationHost.split.shown?.middle == nil }
        XCTAssertEqual(columns.splitViewItems.count, 2)
    }
}
#endif
