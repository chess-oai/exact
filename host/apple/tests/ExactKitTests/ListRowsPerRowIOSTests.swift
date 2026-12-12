#if os(iOS)
import ExactCore
import UIKit
import XCTest
@testable import ExactKit
@testable import ExactNavigation
@testable import ExactControls
@testable import ExactCollections

/// Issue #3287: per-row projection and menu dependence in `ListRowsIOS.swift`.
/// Filling and retiring rows after a `radiogroup`, `tablist`, or menu row runs
/// zero navigation, segment, and menu syncs, while touching, removing, moving,
/// or shifting any watched row (or a popover scroll) runs the required sync,
/// matching a full-sync oracle after every batch.
final class ListRowsPerRowIOSTests: XCTestCase {
    func snapshot(_ view: Int, revision: Int, rows: [[String: Any]] = []) -> [String: Any] {
        ["view": view, "revision": revision, "scrollSequence": 0, "count": 50, "totalExtent": 2400, "rows": rows]
    }

    func hostedSession(_ label: String) -> (ExactSession, UIWindow) {
        let session = ExactApp.shared.makeSession(label: "\(label)-\(UUID().uuidString)")
        let view = ExactView(session: session)
        let host = UIViewController()
        let scene = UIApplication.shared.connectedScenes.first as? UIWindowScene
        let window = scene.map { UIWindow(windowScene: $0) } ?? UIWindow(frame: CGRect(x: 0, y: 0, width: 390, height: 844))
        window.frame = CGRect(x: 0, y: 0, width: 390, height: 844)
        window.rootViewController = host
        window.makeKeyAndVisible()
        view.frame = host.view.bounds
        view.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        host.view.addSubview(view)
        view.layoutIfNeeded()
        // Clear the default embedded plan that `layoutIfNeeded` booted so wire
        // batches run against a clean, window-hosted NavigationHost/SegmentHost/MenuHost.
        let p = session.presenter
        p.onCovers = nil; p.onIntrinsic = nil; p.onScrolled = nil
        p.reset()
        return (session, window)
    }

    func labelButton(_ id: Int, textID: Int, _ label: String, props: [String: Any], handlers: [String] = []) -> [[String: Any]] {
        [
            ["op": "create", "id": id, "kind": "button", "props": props, "handlers": handlers],
            ["op": "create", "id": textID, "kind": "text", "props": ["text": label]],
            ["op": "children", "id": id, "ids": [textID]],
        ]
    }

    func plainRow(_ id: Int, textID: Int, _ title: String, y: Double) -> [[String: Any]] {
        [
            ["op": "create", "id": id, "kind": "view"],
            ["op": "create", "id": textID, "kind": "text", "props": ["text": title]],
            ["op": "children", "id": id, "ids": [textID]],
            ["op": "frame", "id": id, "x": 0.0, "y": y, "w": 390.0, "h": 44.0],
            ["op": "frame", "id": textID, "x": 12.0, "y": 12.0, "w": 200.0, "h": 20.0],
        ]
    }

    /// Minimal repro from #3287: a virtualized list holding a `radiogroup` (wrapped
    /// in row 0 or directly at row 0) or a `tablist` in row 0 skips `navigation.sync`,
    /// `segments.sync`, and `menus.sync` across fills and retires below row 0, and
    /// reuses one `ListRowDependencies` build across the fill sequence.
    func testRadiogroupAndTablistInRowZeroSkipSyncsOnFillsAndRetiresBelow() throws {
        for (label, role, directChild) in [
            ("wrapped-radiogroup", "radiogroup", false),
            ("direct-radiogroup", "radiogroup", true),
            ("wrapped-tablist", "tablist", false),
        ] {
            let (session, window) = hostedSession("row0-\(label)")
            defer { session.destroy(); window.isHidden = true }
            let p = session.presenter
            let segHost = try XCTUnwrap(p.segments as? SegmentHost)
            let itemRole = role == "radiogroup" ? "radio" : "tab"
            let selKey = role == "radiogroup" ? "accessibilityChecked" : "accessibilitySelected"

            let groupID = directChild ? 10 : 11
            var mountOps: [[String: Any]] = [
                ["op": "collections", "items": [snapshot(5, revision: 1, rows: [["view": 10, "root": 10, "epoch": 1]])]],
                ["op": "create", "id": 1, "kind": "view", "props": ["navigationBack": "back"]],
                ["op": "create", "id": 2, "kind": "view", "props": ["navigationKey": "diary", "navigationScroll": "diary-list"]],
                ["op": "create", "id": 3, "kind": "view", "props": ["semanticTag": "header"]],
                ["op": "create", "id": 4, "kind": "text", "props": ["semanticTag": "h1", "text": "Diary"]],
                ["op": "create", "id": 5, "kind": "list", "props": ["id": "diary-list"], "style": ["overflow_y": "scroll"]],
            ]
            if !directChild {
                mountOps.append(["op": "create", "id": 10, "kind": "view"])
            }
            mountOps += [
                ["op": "create", "id": groupID, "kind": "view", "props": ["accessibilityRole": role, "accessibilityLabel": "Show"]],
            ] + labelButton(12, textID: 13, "Eaten", props: ["accessibilityRole": itemRole, selKey: "true"], handlers: ["press"])
              + labelButton(14, textID: 15, "Planned", props: ["accessibilityRole": itemRole, selKey: "false"], handlers: ["press"]) + [
                ["op": "children", "id": groupID, "ids": [12, 14]],
            ]
            if !directChild {
                mountOps.append(["op": "children", "id": 10, "ids": [groupID]])
            }
            mountOps += plainRow(20, textID: 21, "Food 0", y: 44.0) + [
                ["op": "children", "id": 3, "ids": [4]],
                ["op": "children", "id": 5, "ids": [10, 20]],
                ["op": "children", "id": 2, "ids": [3, 5]],
                ["op": "children", "id": 1, "ids": [2]],
                ["op": "roots", "ids": [1]],
                ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 390.0, "h": 844.0],
                ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 390.0, "h": 844.0],
                ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 390.0, "h": 44.0],
                ["op": "frame", "id": 5, "x": 0.0, "y": 44.0, "w": 390.0, "h": 800.0],
                ["op": "frame", "id": 10, "x": 0.0, "y": 0.0, "w": 390.0, "h": 44.0],
                ["op": "frame", "id": groupID, "x": 0.0, "y": 0.0, "w": 390.0, "h": 44.0],
                ["op": "content", "id": 5, "w": 390.0, "h": 2000.0],
            ]
            p.apply(wireBatch(mountOps, segments: [segmented(UInt32(groupID), [12, 14])]))
            let control = try XCTUnwrap(segHost.control(of: UInt32(groupID)), "\(label): initial segmented control mounted")
            XCTAssertEqual(control.selectedSegmentIndex, 0, label)
            XCTAssertFalse(p.navigationHost.syncOwed, "\(label): initial mount leaves no sync owed")

            let navBefore = p.navigationHost.syncCalls
            let segBefore = segHost.syncCount
            let menuBefore = p.menus.kept.syncCount
            let buildsBefore = p.listRowDependencyBuilds

            var liveRows = [10, 20]
            for i in 1...8 {
                let rowID = 100 + i * 2
                liveRows.append(rowID)
                let fill = plainRow(rowID, textID: rowID + 1, "Food \(i)", y: Double(44 * (i + 1))) + [
                    ["op": "children", "id": 5, "ids": liveRows],
                    ["op": "content", "id": 5, "w": 390.0, "h": Double(2000 + i * 44)],
                    ["op": "collections", "items": [snapshot(5, revision: i + 1, rows: liveRows.map { ["view": $0, "root": $0, "epoch": 1] })]],
                ]
                p.apply(wireBatch(fill))
                XCTAssertNotNil(p.listRowDependencies, "\(label) fill \(i): rowFill should retain listRowDependencies")
            }
            // Edit a plain row below row 0, then retire rows below row 0.
            p.apply(wireBatch([["op": "props", "id": 103, "set": ["text": "Food 1 updated"]]]))
            let retired = liveRows.removeLast()
            p.apply(wireBatch([
                ["op": "destroy", "id": retired + 1],
                ["op": "destroy", "id": retired],
                ["op": "children", "id": 5, "ids": liveRows],
                ["op": "content", "id": 5, "w": 390.0, "h": 2300.0],
            ]))

            XCTAssertEqual(p.navigationHost.syncCalls - navBefore, 0, "\(label): fills/retires below row 0 must run 0 nav syncs")
            XCTAssertEqual(segHost.syncCount - segBefore, 0, "\(label): fills/retires below row 0 must run 0 segment syncs")
            XCTAssertEqual(p.menus.kept.syncCount - menuBefore, 0, "\(label): fills/retires below row 0 must run 0 menu syncs")
            XCTAssertEqual(p.listRowDependencyBuilds - buildsBefore, 1, "\(label): dependencies built once across fills")
        }
    }

    /// Toggling, restyling, removing, reordering, shifting origin/fitHeight, or
    /// inserting a new row before or carrying a `read` node must run projection and
    /// segment sync.
    func testTouchingReorderingRemovingOrShiftingReadRowRunsSync() throws {
        let (session, window) = hostedSession("read-row-mutations")
        defer { session.destroy(); window.isHidden = true }
        let p = session.presenter
        let segHost = try XCTUnwrap(p.segments as? SegmentHost)

        let mount: [[String: Any]] = [
            ["op": "collections", "items": [snapshot(5, revision: 1)]],
            ["op": "create", "id": 1, "kind": "view", "props": ["navigationBack": "back"]],
            ["op": "create", "id": 2, "kind": "view", "props": ["navigationKey": "home", "navigationScroll": "main-list"]],
            ["op": "create", "id": 3, "kind": "view", "props": ["semanticTag": "header"]],
            ["op": "create", "id": 4, "kind": "text", "props": ["semanticTag": "h1", "accessibilityRole": "heading", "accessibilityHeadingLevel": "1", "text": "Home"]],
            ["op": "create", "id": 5, "kind": "list", "props": ["id": "main-list"], "style": ["overflow_y": "scroll"]],
            ["op": "create", "id": 10, "kind": "view"],
            ["op": "create", "id": 11, "kind": "view", "props": ["accessibilityRole": "radiogroup"]],
        ] + labelButton(12, textID: 13, "Eaten", props: ["accessibilityRole": "radio", "accessibilityChecked": "true"], handlers: ["press"])
          + labelButton(14, textID: 15, "Planned", props: ["accessibilityRole": "radio", "accessibilityChecked": "false"], handlers: ["press"])
          + plainRow(20, textID: 21, "Meal 1", y: 44.0)
          + [
            // Off-list box holding a tablist, used to test moving a read-holder into the list.
            ["op": "create", "id": 60, "kind": "view"],
            ["op": "create", "id": 61, "kind": "view", "props": ["accessibilityRole": "tablist"]],
            ["op": "children", "id": 60, "ids": [61]],
            ["op": "children", "id": 11, "ids": [12, 14]],
            ["op": "children", "id": 10, "ids": [11]],
            ["op": "children", "id": 5, "ids": [10, 20]],
            ["op": "children", "id": 3, "ids": [4]],
            ["op": "children", "id": 2, "ids": [3, 5, 60]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 390.0, "h": 844.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 390.0, "h": 844.0],
            ["op": "frame", "id": 5, "x": 0.0, "y": 44.0, "w": 390.0, "h": 800.0],
            ["op": "frame", "id": 10, "x": 0.0, "y": 0.0, "w": 390.0, "h": 44.0],
            ["op": "frame", "id": 11, "x": 0.0, "y": 0.0, "w": 390.0, "h": 44.0],
            ["op": "content", "id": 5, "w": 390.0, "h": 1200.0],
        ]
        p.apply(wireBatch(mount, segments: [segmented(11, [12, 14])]))
        let control = try XCTUnwrap(segHost.control(of: 11))
        XCTAssertEqual(control.selectedSegmentIndex, 0)

        // 1. Toggling aria-checked in row 0 runs both nav and segment sync.
        var nav = p.navigationHost.syncCalls, seg = segHost.syncCount
        p.apply(wireBatch([
            ["op": "props", "id": 12, "set": ["accessibilityChecked": "false"]],
            ["op": "props", "id": 14, "set": ["accessibilityChecked": "true"]],
        ]))
        XCTAssertEqual(p.navigationHost.syncCalls, nav + 1, "toggling radio in row 0 runs nav sync")
        XCTAssertEqual(segHost.syncCount, seg + 1, "toggling radio in row 0 runs segment sync")
        XCTAssertEqual(control.selectedSegmentIndex, 1)

        // 2. Restyling row 0 runs sync.
        nav = p.navigationHost.syncCalls; seg = segHost.syncCount
        p.apply(wireBatch([["op": "style", "id": 10, "style": ["opacity": 0.9]]]))
        XCTAssertEqual(p.navigationHost.syncCalls, nav + 1, "restyling row 0 runs nav sync")
        XCTAssertEqual(segHost.syncCount, seg + 1, "restyling row 0 runs segment sync")

        // 3. Shifting contentOrigin or fitHeight on the list runs sync.
        nav = p.navigationHost.syncCalls; seg = segHost.syncCount
        p.apply(wireBatch([["op": "content", "id": 5, "x": 0.0, "y": -12.0, "w": 390.0, "h": 1200.0]]))
        XCTAssertEqual(p.navigationHost.syncCalls, nav + 1, "shifting contentOrigin runs nav sync")
        XCTAssertEqual(segHost.syncCount, seg + 1, "shifting contentOrigin runs segment sync")

        nav = p.navigationHost.syncCalls; seg = segHost.syncCount
        p.apply(wireBatch([["op": "content", "id": 5, "x": 0.0, "y": -12.0, "w": 390.0, "h": 1200.0, "fitHeight": 500.0]]))
        XCTAssertEqual(p.navigationHost.syncCalls, nav + 1, "changing fitHeight runs nav sync")
        XCTAssertEqual(segHost.syncCount, seg + 1, "changing fitHeight runs segment sync")

        // 4. Inserting a plain row before row 0 runs sync.
        nav = p.navigationHost.syncCalls; seg = segHost.syncCount
        p.apply(wireBatch(plainRow(30, textID: 31, "Banner", y: 0.0) + [
            ["op": "children", "id": 5, "ids": [30, 10, 20]],
        ]))
        XCTAssertEqual(p.navigationHost.syncCalls, nav + 1, "inserting before row 0 runs nav sync")
        XCTAssertEqual(segHost.syncCount, seg + 1, "inserting before row 0 runs segment sync")

        // 5. Destroying the plain row before row 0 (now at index 0 < lastReadRowIndex=1) directly runs sync.
        nav = p.navigationHost.syncCalls; seg = segHost.syncCount
        p.apply(wireBatch([["op": "destroy", "id": 31], ["op": "destroy", "id": 30]]))
        XCTAssertEqual(p.navigationHost.syncCalls, nav + 1, "destroying a row before read row runs nav sync")
        XCTAssertEqual(segHost.syncCount, seg + 1, "destroying a row before read row runs segment sync")

        // 6. Reordering row 0 past row 1 runs sync.
        nav = p.navigationHost.syncCalls; seg = segHost.syncCount
        p.apply(wireBatch([["op": "children", "id": 5, "ids": [20, 10]]]))
        XCTAssertEqual(p.navigationHost.syncCalls, nav + 1, "reordering row 0 runs nav sync")
        XCTAssertEqual(segHost.syncCount, seg + 1, "reordering row 0 runs segment sync")

        // Move row 0 back to index 0, then verify moving a read-holder (60), creating a tablist
        // below row 0, or detaching a radio out of row 0 into a plain row all run sync.
        p.apply(wireBatch([["op": "children", "id": 5, "ids": [10, 20]]]))
        nav = p.navigationHost.syncCalls; seg = segHost.syncCount
        p.apply(wireBatch([["op": "children", "id": 5, "ids": [10, 20, 60]]]))
        XCTAssertGreaterThan(p.navigationHost.syncCalls, nav, "placing an existing read-holder below row 0 runs nav sync")
        XCTAssertGreaterThan(segHost.syncCount, seg)

        // Move 60 back out, then test creating a new row containing a tablist below row 0.
        p.apply(wireBatch([["op": "children", "id": 5, "ids": [10, 20]], ["op": "children", "id": 2, "ids": [3, 5, 60]]]))
        nav = p.navigationHost.syncCalls; seg = segHost.syncCount
        p.apply(wireBatch([
            ["op": "create", "id": 70, "kind": "view"],
            ["op": "create", "id": 71, "kind": "view", "props": ["accessibilityRole": "tablist"]],
            ["op": "children", "id": 70, "ids": [71]],
            ["op": "children", "id": 5, "ids": [10, 20, 70]],
        ]))
        XCTAssertGreaterThan(p.navigationHost.syncCalls, nav, "creating a row with a tablist below row 0 runs nav sync")
        XCTAssertGreaterThan(segHost.syncCount, seg)

        // Detaching a child text out of row 0's radiogroup into plain row 20 runs sync.
        p.apply(wireBatch([["op": "children", "id": 5, "ids": [10, 20]], ["op": "destroy", "id": 71], ["op": "destroy", "id": 70]]))
        nav = p.navigationHost.syncCalls; seg = segHost.syncCount
        p.apply(wireBatch([["op": "children", "id": 20, "ids": [21, 13]]]))
        XCTAssertGreaterThan(p.navigationHost.syncCalls, nav, "detaching a node out of a read row runs nav sync")
        XCTAssertGreaterThan(segHost.syncCount, seg)
        p.apply(wireBatch([["op": "children", "id": 12, "ids": [13]], ["op": "children", "id": 20, "ids": [21]]]))

        // 7. Removing row 0 via children op (without destroying it) runs sync.
        nav = p.navigationHost.syncCalls; seg = segHost.syncCount
        p.apply(wireBatch([["op": "children", "id": 5, "ids": [20]]]))
        XCTAssertEqual(p.navigationHost.syncCalls, nav + 1, "dropping row 0 via children op runs nav sync")
        XCTAssertEqual(segHost.syncCount, seg + 1)

        // 8. Resizing list frame while holding a read row runs sync.
        p.apply(wireBatch([["op": "children", "id": 5, "ids": [10, 20]]]))
        nav = p.navigationHost.syncCalls
        p.apply(wireBatch([["op": "frame", "id": 5, "x": 0.0, "y": 44.0, "w": 390.0, "h": 760.0]]))
        XCTAssertEqual(p.navigationHost.syncCalls, nav + 1, "resizing a list with a read row runs nav sync")
    }

    /// Per-row menu dependence: filling and retiring plain rows below a menu row
    /// runs 0 menu syncs; editing, reordering, removing, inserting before, or
    /// introducing a menu row runs `menus.sync()`, and a scroll/list that is itself
    /// a popover still syncs menus on row changes.
    func testPerRowMenuDependenceAndPopoverListSync() throws {
        if ExactEnv.agentPaints { throw XCTSkip("UIKit menus are disabled while agent paints") }
        let (session, window) = hostedSession("per-row-menus")
        defer { session.destroy(); window.isHidden = true }
        let p = session.presenter
        let segHost = try XCTUnwrap(p.segments as? SegmentHost)

        let mount: [[String: Any]] = [
            ["op": "collections", "items": [snapshot(5, revision: 1)]],
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 5, "kind": "list", "style": ["overflow_y": "scroll"]],
            // Row 0 (id 10): meal header with a menu invoker button (11) and its popover (15).
            ["op": "create", "id": 10, "kind": "view"],
            ["op": "create", "id": 15, "kind": "view", "props": ["id": "meal-menu", "popover": "auto", "accessibilityRole": "menu"]],
        ] + labelButton(11, textID: 12, "Meal Actions", props: ["popovertarget": "meal-menu"])
          + labelButton(16, textID: 17, "Copy", props: ["popovertarget": "meal-menu", "popovertargetaction": "hide"], handlers: ["press"])
          + plainRow(20, textID: 21, "Oats", y: 44.0)
          // Off-list box holding a link (menu node), and a scroll that is itself a popover.
          + [
            ["op": "create", "id": 40, "kind": "view"],
            ["op": "create", "id": 41, "kind": "button", "props": ["href": "https://expo.dev"]],
            ["op": "children", "id": 40, "ids": [41]],
            ["op": "create", "id": 50, "kind": "scroll", "props": ["id": "pop-scroll", "popover": "auto"]],
        ] + labelButton(51, textID: 52, "First", props: ["popovertarget": "pop-scroll", "popovertargetaction": "hide"], handlers: ["press"])
          + labelButton(53, textID: 54, "Open Pop Scroll", props: ["popovertarget": "pop-scroll"]) + [
            ["op": "children", "id": 50, "ids": [51]],
            ["op": "children", "id": 15, "ids": [16]],
            ["op": "children", "id": 10, "ids": [11, 15]],
            ["op": "children", "id": 5, "ids": [10, 20]],
            ["op": "children", "id": 1, "ids": [5, 40, 50, 53]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 390.0, "h": 844.0],
            ["op": "frame", "id": 5, "x": 0.0, "y": 0.0, "w": 390.0, "h": 700.0],
            ["op": "frame", "id": 10, "x": 0.0, "y": 0.0, "w": 390.0, "h": 44.0],
            ["op": "frame", "id": 11, "x": 0.0, "y": 0.0, "w": 120.0, "h": 44.0],
            ["op": "frame", "id": 53, "x": 0.0, "y": 720.0, "w": 160.0, "h": 44.0],
            ["op": "content", "id": 5, "w": 390.0, "h": 2000.0],
        ]
        p.apply(wireBatch(mount))
        XCTAssertTrue(try XCTUnwrap(p.views[11]).subviews.contains { $0 is MenuButton })
        XCTAssertTrue(try XCTUnwrap(p.views[53]).subviews.contains { $0 is MenuButton })

        // 1. Plain row fills, edits, and retires below row 0 run 0 menu, nav, and segment syncs.
        let navBefore = p.navigationHost.syncCalls
        let segBefore = segHost.syncCount
        let menuBefore = p.menus.kept.syncCount
        var liveRows = [10, 20]
        for i in 1...5 {
            let rowID = 200 + i * 2
            liveRows.append(rowID)
            p.apply(wireBatch(plainRow(rowID, textID: rowID + 1, "Food \(i)", y: Double(44 * (i + 1))) + [
                ["op": "children", "id": 5, "ids": liveRows],
                ["op": "content", "id": 5, "w": 390.0, "h": Double(2000 + i * 44)],
            ]))
        }
        p.apply(wireBatch([["op": "props", "id": 21, "set": ["text": "Oats updated"]]]))
        let dropID = liveRows.removeLast()
        p.apply(wireBatch([
            ["op": "destroy", "id": dropID + 1],
            ["op": "destroy", "id": dropID],
            ["op": "children", "id": 5, "ids": liveRows],
        ]))
        XCTAssertEqual(p.navigationHost.syncCalls, navBefore, "plain fills/retires below menu row skip nav")
        XCTAssertEqual(segHost.syncCount, segBefore, "plain fills/retires below menu row skip segments")
        XCTAssertEqual(p.menus.kept.syncCount, menuBefore, "plain fills/retires below menu row skip menus")

        // 2. Editing text inside row 0 (the menu row) runs menus.sync() while still skipping nav & segments.
        p.apply(wireBatch([["op": "props", "id": 12, "set": ["text": "Dinner Actions"]]]))
        XCTAssertEqual(p.navigationHost.syncCalls, navBefore, "editing menu row still skips nav")
        XCTAssertEqual(segHost.syncCount, segBefore, "editing menu row still skips segments")
        XCTAssertEqual(p.menus.kept.syncCount, menuBefore + 1, "editing menu row runs menus.sync()")
        XCTAssertEqual(p.views[11]?.subviews.compactMap { $0 as? MenuButton }.first?.accessibilityLabel, "Dinner Actions")

        // 3. Reordering row 0, shifting contentOrigin, or inserting a menu-holder below row 0 runs menus.sync().
        var menus = p.menus.kept.syncCount
        p.apply(wireBatch([["op": "content", "id": 5, "x": 0.0, "y": -8.0, "w": 390.0, "h": 2200.0]]))
        XCTAssertEqual(p.menus.kept.syncCount, menus + 1, "shifting contentOrigin on list with menu row runs menus.sync()")

        menus = p.menus.kept.syncCount
        p.apply(wireBatch([["op": "children", "id": 5, "ids": liveRows + [40]]]))
        XCTAssertEqual(p.menus.kept.syncCount, menus + 1, "placing a menu-holding subtree into list runs menus.sync()")
        p.apply(wireBatch([["op": "children", "id": 5, "ids": liveRows], ["op": "children", "id": 1, "ids": [5, 40, 50, 53]]]))

        menus = p.menus.kept.syncCount
        p.apply(wireBatch(plainRow(300, textID: 301, "Before", y: 0.0) + [["op": "children", "id": 5, "ids": [300] + liveRows]]))
        XCTAssertEqual(p.menus.kept.syncCount, menus + 1, "inserting before row 0 runs menus.sync()")

        // 4. A scroll that is itself a popover (`pop-scroll`, id 50), a `role="group"`
        //    scroll under a popover, and a scroll inside a `popovertarget` button all
        //    sync menus on row changes.
        menus = p.menus.kept.syncCount
        p.apply(wireBatch([
            ["op": "create", "id": 55, "kind": "text", "props": ["text": "Not a button"]],
            ["op": "children", "id": 50, "ids": [51, 55]],
        ]))
        XCTAssertEqual(p.menus.kept.syncCount, menus + 1, "adding a row to a popover scroll runs menus.sync()")
        XCTAssertFalse(try XCTUnwrap(p.views[53]).subviews.contains { $0 is MenuButton }, "popover scroll became non-menu immediately")

        // Mount a popover containing a `scroll role="group"` (62) and a `popovertarget` button
        // containing a `scroll` (71), then check edits inside both trigger `menus.sync()`.
        p.apply(wireBatch([
            ["op": "create", "id": 60, "kind": "view", "props": ["id": "grp-pop", "popover": "auto"]],
            ["op": "create", "id": 62, "kind": "scroll", "props": ["accessibilityRole": "group"]],
        ] + labelButton(63, textID: 64, "Item", props: ["popovertarget": "grp-pop", "popovertargetaction": "hide"], handlers: ["press"])
          + labelButton(65, textID: 66, "Open Group", props: ["popovertarget": "grp-pop"]) + [
            ["op": "create", "id": 70, "kind": "button", "props": ["popovertarget": "meal-menu"]],
            ["op": "create", "id": 71, "kind": "scroll"],
            ["op": "create", "id": 72, "kind": "text", "props": ["text": "Old Title"]],
            ["op": "children", "id": 62, "ids": [63]],
            ["op": "children", "id": 60, "ids": [62]],
            ["op": "children", "id": 71, "ids": [72]],
            ["op": "children", "id": 70, "ids": [71]],
            ["op": "children", "id": 1, "ids": [5, 40, 50, 53, 60, 65, 70]],
            ["op": "frame", "id": 65, "x": 0.0, "y": 768.0, "w": 160.0, "h": 44.0],
            ["op": "frame", "id": 70, "x": 180.0, "y": 768.0, "w": 160.0, "h": 44.0],
        ]))
        XCTAssertTrue(try XCTUnwrap(p.views[65]).subviews.contains { $0 is MenuButton })
        XCTAssertEqual(p.views[70]?.subviews.compactMap { $0 as? MenuButton }.first?.accessibilityLabel, "Old Title")

        menus = p.menus.kept.syncCount
        p.apply(wireBatch([
            ["op": "create", "id": 67, "kind": "text", "props": ["text": "Breaks group"]],
            ["op": "children", "id": 62, "ids": [63, 67]],
        ]))
        XCTAssertEqual(p.menus.kept.syncCount, menus + 1, "scroll role=group under popover runs menus.sync()")
        XCTAssertFalse(try XCTUnwrap(p.views[65]).subviews.contains { $0 is MenuButton })

        menus = p.menus.kept.syncCount
        p.apply(wireBatch([["op": "props", "id": 72, "set": ["text": "New Title"]]]))
        XCTAssertEqual(p.menus.kept.syncCount, menus + 1, "scroll inside popovertarget button runs menus.sync()")
        XCTAssertEqual(p.views[70]?.subviews.compactMap { $0 as? MenuButton }.first?.accessibilityLabel, "New Title")
    }

    private struct ProjectionAndMenuSnapshot: Equatable {
        struct SegmentState: Equatable {
            let id: UInt32, count: Int, selected: Int, titles: [String]
            let segmentLabels: [String?], imageLabels: [String?], controlLabel: String?
            let enabled: Bool, hiddenMembers: [Bool]
        }
        struct MenuOverlayState: Equatable {
            let id: UInt32, hasMenuButton: Bool, label: String?, enabled: Bool, notEnabled: Bool, popoverID: UInt32?
        }
        let route: String?, stack: [String], contentScroller: Int?, collapseScroller: Int?
        let title: String?, scrollsToTopID: UInt32?
        let segments: [SegmentState]
        let menus: [MenuOverlayState]
        let contextSources: [UInt32: Bool]
        let hiddenPopovers: [UInt32: Bool]
    }

    private func captureSnapshot(_ p: Presenter, groups: [UInt32], members: [UInt32: [UInt32]],
                                 invokers: [UInt32], contexts: [UInt32], popovers: [UInt32]) -> ProjectionAndMenuSnapshot {
        let obs = p.navigationHost.observation()
        let segHost = p.segments as? SegmentHost
        let segStates = groups.map { gid -> ProjectionAndMenuSnapshot.SegmentState in
            let c = segHost?.control(of: gid)
            let n = c?.numberOfSegments ?? 0
            let titles = (0..<n).map { c?.titleForSegment(at: $0) ?? "" }
            let segmentLabels = (c as? LabelledSegmentedControl)?.segmentLabels ?? []
            let imageLabels = (0..<n).map { c?.imageForSegment(at: $0)?.accessibilityLabel }
            let hidden = (members[gid] ?? []).map { p.views[$0]?.isHidden ?? true }
            return .init(id: gid, count: n, selected: c?.selectedSegmentIndex ?? -1, titles: titles,
                         segmentLabels: segmentLabels, imageLabels: imageLabels, controlLabel: c?.accessibilityLabel,
                         enabled: c?.isEnabled ?? false, hiddenMembers: hidden)
        }
        let menuStates = invokers.map { id -> ProjectionAndMenuSnapshot.MenuOverlayState in
            let btn = p.views[id]?.subviews.compactMap { $0 as? MenuButton }.first
            return .init(id: id, hasMenuButton: btn != nil, label: btn?.accessibilityLabel,
                         enabled: btn?.isEnabled ?? false,
                         notEnabled: btn?.accessibilityTraits.contains(.notEnabled) ?? false,
                         popoverID: btn?.popover?.id)
        }
        let ctx = Dictionary(uniqueKeysWithValues: contexts.map { id in
            let has = p.views[id]?.interactions.contains { ($0 as? UIContextMenuInteraction)?.delegate === p.menus.context } ?? false
            return (id, has)
        })
        let hidden = Dictionary(uniqueKeysWithValues: popovers.map { ($0, p.views[$0]?.isHidden ?? true) })
        let top = p.navigationHost.activeRoute
        let scrollsToTopID = p.views.values.first { $0.scrollView === p.navigationHost.scrollsToTopSelection }?.id
        return ProjectionAndMenuSnapshot(
            route: obs["route"] as? String,
            stack: obs["stack"] as? [String] ?? [],
            contentScroller: obs["contentScroller"] as? Int,
            collapseScroller: obs["collapseScroller"] as? Int,
            title: top?.navigationItem.title,
            scrollsToTopID: scrollsToTopID,
            segments: segStates,
            menus: menuStates,
            contextSources: ctx,
            hiddenPopovers: hidden
        )
    }

    /// Equivalence oracle: across a sequence of fills, edits, retires, toggles,
    /// reorders, removals, and origin shifts, every batch taken as rows-only leaves
    /// navigation, segment, and menu state equal to a full-sync oracle.
    func testRowsOnlyBatchesMatchFullSyncOracleForNavigationSegmentsAndMenus() throws {
        if ExactEnv.agentPaints { throw XCTSkip("UIKit menus are disabled while agent paints") }
        let (sessionA, windowA) = hostedSession("oracle-actual")
        let (sessionO, windowO) = hostedSession("oracle-full")
        defer {
            sessionA.destroy(); sessionO.destroy()
            windowA.isHidden = true; windowO.isHidden = true
        }
        let actual = sessionA.presenter, oracle = sessionO.presenter
        let segA = try XCTUnwrap(actual.segments as? SegmentHost)

        let groups: [UInt32] = [11]
        let members: [UInt32: [UInt32]] = [11: [12, 14]]
        let invokers: [UInt32] = [21]
        let contexts: [UInt32] = [21, 31]
        let popovers: [UInt32] = [25]

        func applyAndVerify(_ ops: [[String: Any]], segments: [[String: Any]]? = nil,
                            expectNavSync: Bool? = nil, expectSegSync: Bool? = nil, expectMenuSync: Bool? = nil,
                            label: String, file: StaticString = #filePath, line: UInt = #line) {
            let batchA = segments.map { wireBatch(ops, segments: $0) } ?? wireBatch(ops)
            let batchO = segments.map { wireBatch(ops, segments: $0) } ?? wireBatch(ops)
            let navBefore = actual.navigationHost.syncCalls
            let segBefore = segA.syncCount
            let menuBefore = actual.menus.kept.syncCount

            actual.apply(batchA)
            oracle.apply(batchO)
            oracle.navigationHost.sync(batchO)
            oracle.segments.sync()
            oracle.menus.sync()
            oracle.menus.updateKeptMenu()

            if let expectNavSync {
                XCTAssertEqual(actual.navigationHost.syncCalls > navBefore, expectNavSync, "nav sync mismatch at \(label)", file: file, line: line)
            }
            if let expectSegSync {
                XCTAssertEqual(segA.syncCount > segBefore, expectSegSync, "segment sync mismatch at \(label)", file: file, line: line)
            }
            if let expectMenuSync {
                XCTAssertEqual(actual.menus.kept.syncCount > menuBefore, expectMenuSync, "menu sync mismatch at \(label)", file: file, line: line)
            }
            let snapA = captureSnapshot(actual, groups: groups, members: members, invokers: invokers, contexts: contexts, popovers: popovers)
            let snapO = captureSnapshot(oracle, groups: groups, members: members, invokers: invokers, contexts: contexts, popovers: popovers)
            XCTAssertEqual(snapA, snapO, "diverged from full-sync oracle at \(label)", file: file, line: line)
        }

        let initial: [[String: Any]] = [
            ["op": "collections", "items": [snapshot(5, revision: 1)]],
            ["op": "create", "id": 1, "kind": "view", "props": ["navigationBack": "back"]],
            ["op": "create", "id": 2, "kind": "view", "props": ["navigationKey": "diary", "navigationScroll": "diary-list"]],
            ["op": "create", "id": 3, "kind": "view", "props": ["semanticTag": "header"]],
            ["op": "create", "id": 4, "kind": "text", "props": ["semanticTag": "h1", "text": "Diary"]],
            ["op": "create", "id": 5, "kind": "list", "props": ["id": "diary-list"], "style": ["overflow_y": "scroll"]],
            // Row 0 (id 10): radiogroup
            ["op": "create", "id": 10, "kind": "view"],
            ["op": "create", "id": 11, "kind": "view", "props": ["accessibilityRole": "radiogroup"]],
        ] + labelButton(12, textID: 13, "Eaten", props: ["accessibilityRole": "radio", "accessibilityChecked": "true"], handlers: ["press"])
          + labelButton(14, textID: 15, "Planned", props: ["accessibilityRole": "radio", "accessibilityChecked": "false"], handlers: ["press"]) + [
            // Row 1 (id 20): menu invoker + contextPopover + menu popover
            ["op": "create", "id": 20, "kind": "view"],
            ["op": "create", "id": 25, "kind": "view", "props": ["id": "meal-menu", "popover": "auto", "accessibilityRole": "menu"]],
        ] + labelButton(21, textID: 22, "Breakfast", props: ["popovertarget": "meal-menu", "contextPopover": "meal-menu"])
          + labelButton(26, textID: 27, "Log", props: ["popovertarget": "meal-menu", "popovertargetaction": "hide"], handlers: ["press"])
          + plainRow(30, textID: 31, "Eggs", y: 88.0) + [
            ["op": "children", "id": 11, "ids": [12, 14]],
            ["op": "children", "id": 10, "ids": [11]],
            ["op": "children", "id": 25, "ids": [26]],
            ["op": "children", "id": 20, "ids": [21, 25]],
            ["op": "children", "id": 5, "ids": [10, 20, 30]],
            ["op": "children", "id": 3, "ids": [4]],
            ["op": "children", "id": 2, "ids": [3, 5]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 390.0, "h": 844.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 390.0, "h": 844.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 390.0, "h": 44.0],
            ["op": "frame", "id": 5, "x": 0.0, "y": 44.0, "w": 390.0, "h": 800.0],
            ["op": "frame", "id": 10, "x": 0.0, "y": 0.0, "w": 390.0, "h": 44.0],
            ["op": "frame", "id": 11, "x": 0.0, "y": 0.0, "w": 390.0, "h": 44.0],
            ["op": "frame", "id": 20, "x": 0.0, "y": 44.0, "w": 390.0, "h": 44.0],
            ["op": "frame", "id": 21, "x": 0.0, "y": 0.0, "w": 160.0, "h": 44.0],
            ["op": "content", "id": 5, "w": 390.0, "h": 1200.0],
        ]
        applyAndVerify(initial, segments: [segmented(11, [12, 14])], label: "initial mount")

        // Fill rows 2 and 3 after row 0 (radiogroup) and row 1 (menu): 0 syncs everywhere.
        applyAndVerify(plainRow(40, textID: 41, "Toast", y: 132.0) + [
            ["op": "children", "id": 5, "ids": [10, 20, 30, 40]],
            ["op": "content", "id": 5, "w": 390.0, "h": 1400.0],
        ], expectNavSync: false, expectSegSync: false, expectMenuSync: false, label: "fill plain row 3")

        applyAndVerify(plainRow(50, textID: 51, "Coffee", y: 176.0) + [
            ["op": "children", "id": 5, "ids": [10, 20, 30, 40, 50]],
            ["op": "content", "id": 5, "w": 390.0, "h": 1600.0],
        ], expectNavSync: false, expectSegSync: false, expectMenuSync: false, label: "fill plain row 4")

        // Edit and retire plain rows below watched rows: 0 syncs everywhere.
        applyAndVerify([["op": "props", "id": 41, "set": ["text": "Sourdough Toast"]]],
                       expectNavSync: false, expectSegSync: false, expectMenuSync: false, label: "edit plain row")
        applyAndVerify([
            ["op": "destroy", "id": 51], ["op": "destroy", "id": 50],
            ["op": "children", "id": 5, "ids": [10, 20, 30, 40]],
        ], expectNavSync: false, expectSegSync: false, expectMenuSync: false, label: "retire plain row")

        // Edit menu row (row 1): skips nav & segments, runs menus.
        applyAndVerify([["op": "props", "id": 22, "set": ["text": "Lunch"]]],
                       expectNavSync: false, expectSegSync: false, expectMenuSync: true, label: "rename menu invoker in row 1")
        applyAndVerify([["op": "props", "id": 21, "set": ["disabled": "true"]]],
                       expectNavSync: false, expectSegSync: false, expectMenuSync: true, label: "disable menu invoker in row 1")

        // Toggle radiogroup in row 0: runs nav & segments while skipping menus (menu sits in row 1).
        applyAndVerify([
            ["op": "props", "id": 12, "set": ["accessibilityChecked": "false"]],
            ["op": "props", "id": 14, "set": ["accessibilityChecked": "true"]],
        ], expectNavSync: true, expectSegSync: true, expectMenuSync: false, label: "toggle radiogroup in row 0")

        // Turn plain row 30's child into a contextPopover source: skips nav & segments, runs menus.
        applyAndVerify([["op": "props", "id": 31, "set": ["contextPopover": "meal-menu"]]],
                       expectNavSync: false, expectSegSync: false, expectMenuSync: true, label: "promote plain row child to contextPopover")

        // Fill after the new menu row 30 (now index 2): still 0 syncs everywhere.
        applyAndVerify(plainRow(60, textID: 61, "Apple", y: 176.0) + [
            ["op": "children", "id": 5, "ids": [10, 20, 30, 40, 60]],
        ], expectNavSync: false, expectSegSync: false, expectMenuSync: false, label: "fill after updated lastMenuRowIndex")

        // Drop row 0 (radiogroup): runs nav & segments.
        applyAndVerify([["op": "children", "id": 5, "ids": [20, 30, 40, 60]]],
                       expectNavSync: true, expectSegSync: true, label: "drop row 0 radiogroup")

        // Restore row 0 at index 0, then verify plain row fill still skips everything.
        applyAndVerify([["op": "children", "id": 5, "ids": [10, 20, 30, 40, 60]]],
                       expectNavSync: true, expectSegSync: true, label: "restore row 0 radiogroup")
        applyAndVerify([["op": "props", "id": 61, "set": ["text": "Green Apple"]]],
                       expectNavSync: false, expectSegSync: false, expectMenuSync: false, label: "plain edit after restore")
    }

    /// A batch of control reads alone follows the row rule through `Presenter.apply`: a control in
    /// a plain row runs no navigation, segment or menu pass; one in the radiogroup's row runs the
    /// navigation and segment passes, and one in the menu invoker's row runs the menu pass.
    func testControlReadsAloneFollowTheRowRule() throws {
        if ExactEnv.agentPaints { throw XCTSkip("UIKit menus are disabled while agent paints") }
        let (session, window) = hostedSession("control-reads")
        defer { session.destroy(); window.isHidden = true }
        let p = session.presenter
        let segHost = try XCTUnwrap(p.segments as? SegmentHost)
        p.apply(wireBatch([
            ["op": "collections", "items": [snapshot(5, revision: 1)]],
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 5, "kind": "list", "style": ["overflow_y": "scroll"]],
            ["op": "create", "id": 10, "kind": "view"],
            ["op": "create", "id": 11, "kind": "view", "props": ["accessibilityRole": "radiogroup"]],
            ["op": "create", "id": 12, "kind": "control", "props": ["type": "button"]],
            ["op": "create", "id": 20, "kind": "view"],
            ["op": "create", "id": 21, "kind": "control", "props": ["type": "button"]],
            ["op": "create", "id": 30, "kind": "view"],
            ["op": "create", "id": 33, "kind": "control", "props": ["type": "button"]],
            ["op": "create", "id": 35, "kind": "view", "props": ["id": "row-menu", "popover": "auto", "accessibilityRole": "menu"]],
        ] + labelButton(31, textID: 32, "Meal", props: ["popovertarget": "row-menu"])
          + labelButton(36, textID: 37, "Copy", props: ["popovertarget": "row-menu", "popovertargetaction": "hide"], handlers: ["press"]) + [
            ["op": "children", "id": 11, "ids": [12]], ["op": "children", "id": 10, "ids": [11]],
            ["op": "children", "id": 20, "ids": [21]], ["op": "children", "id": 35, "ids": [36]],
            ["op": "children", "id": 30, "ids": [31, 33, 35]], ["op": "children", "id": 5, "ids": [10, 20, 30]],
            ["op": "children", "id": 1, "ids": [5]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 5, "x": 0.0, "y": 0.0, "w": 300.0, "h": 300.0],
        ]))
        func reads(_ id: UInt32, syncs: (nav: Bool, segments: Bool, menus: Bool), _ label: String, line: UInt = #line) {
            var batch = wireBatch([])
            batch.controls = true
            batch.controlReads = [id: ControlRead(face: #"{"title":"A"}"#.data(using: .utf8))]
            let nav = p.navigationHost.syncCalls, segments = segHost.syncCount, menus = p.menus.kept.syncCount
            p.apply(batch)
            XCTAssertEqual(p.navigationHost.syncCalls > nav, syncs.nav, "\(label): navigation pass", line: line)
            XCTAssertEqual(segHost.syncCount > segments, syncs.segments, "\(label): segment pass", line: line)
            XCTAssertEqual(p.menus.kept.syncCount > menus, syncs.menus, "\(label): menu pass", line: line)
        }
        reads(21, syncs: (false, false, false), "a control in a plain row")
        reads(12, syncs: (true, true, false), "a control in the radiogroup's row")
        reads(33, syncs: (false, false, true), "a control in the menu invoker's row")
    }

    /// A flat box's recorded children may still name leaves another box adopted until its own
    /// `children` op arrives. Moving the box above both forgets where each leaf was once, and the
    /// leaves are then found in the row it moved to.
    func testMovingFlatBoxWhoseChildAdoptedItsSiblingsLeavesForgetsEachLeafOnce() throws {
        let p = Presenter()
        func box(_ id: Int) -> [String: Any] {
            ["op": "create", "id": id, "kind": "view", "style": ["width": 10.0, "height": 10.0, "background_color": [[0, 0, 0, 0], [0, 0, 255, 255]]]]
        }
        func row(of id: UInt32) -> UInt32? {
            _ = p.classifyListRows(wireBatch([["op": "style", "id": Int(id), "style": ["background_color": [[0, 0, 0, 0], [255, 0, 0, 255]]]]]))
            if case .inList(_, let row, _)? = p.listRowDependencies?.locs[id] { return row }
            return nil
        }
        p.apply(wireBatch([
            ["op": "collections", "items": [snapshot(5, revision: 1)]],
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 5, "kind": "list", "style": ["overflow_y": "scroll"]],
            ["op": "create", "id": 10, "kind": "view"], ["op": "create", "id": 20, "kind": "view"],
            box(30), box(31), box(32), box(33), box(34),
            ["op": "children", "id": 31, "ids": [33, 34]], ["op": "children", "id": 30, "ids": [31, 32]],
            ["op": "children", "id": 10, "ids": [30]], ["op": "children", "id": 5, "ids": [10, 20]],
            ["op": "children", "id": 1, "ids": [5]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 5, "x": 0.0, "y": 0.0, "w": 300.0, "h": 300.0],
        ]))
        XCTAssertTrue([30, 31, 32, 33, 34].allSatisfy { p.flats.isFlat($0) }, "every box is flat")
        // Box 32 adopts box 31's leaves; box 31's own op has not arrived.
        p.apply(wireBatch([["op": "children", "id": 32, "ids": [33, 34]]]))
        XCTAssertEqual(p.flats.children(of: 31), [33, 34])
        XCTAssertEqual(p.flats.parent(of: 33), 32)
        XCTAssertEqual(row(of: 33), 10)
        let move = wireBatch([["op": "children", "id": 10, "ids": []], ["op": "children", "id": 20, "ids": [30]]])
        _ = p.classifyListRows(move)
        XCTAssertNil(p.listRowDependencies?.locs[33], "moving box 30 forgets where its leaf 33 was")
        p.apply(move)
        XCTAssertEqual(row(of: 33), 20)
    }

    /// A batch carrying `splitChanged` (e.g. an iPad untabbed route's list adding its
    /// first route-linking row) must not take the rows-only shortcut; nor may placing a
    /// detached projected node into a newly created parent.
    func testSplitChangedAndDetachedProjectedChildRejectRowsOnly() throws {
        let (session, window) = hostedSession("split-changed-detached")
        defer { session.destroy(); window.isHidden = true }
        let p = session.presenter

        p.apply(wireBatch([
            ["op": "collections", "items": [snapshot(5, revision: 1)]],
            ["op": "create", "id": 1, "kind": "view", "props": ["navigationBack": "back"]],
            ["op": "create", "id": 2, "kind": "view", "props": ["navigationKey": "home", "navigationScroll": "main-list"]],
            ["op": "create", "id": 3, "kind": "view", "props": ["semanticTag": "header"]],
            ["op": "create", "id": 4, "kind": "text", "props": ["semanticTag": "h1", "accessibilityRole": "heading", "accessibilityHeadingLevel": "1", "text": "Home"]],
            ["op": "create", "id": 5, "kind": "list", "props": ["id": "main-list"], "style": ["overflow_y": "scroll"]],
            ["op": "create", "id": 10, "kind": "view"],
            ["op": "create", "id": 11, "kind": "view", "props": ["accessibilityRole": "radiogroup"]],
        ] + labelButton(12, textID: 13, "A", props: ["accessibilityRole": "radio", "accessibilityChecked": "true"], handlers: ["press"])
          + labelButton(14, textID: 15, "B", props: ["accessibilityRole": "radio", "accessibilityChecked": "false"], handlers: ["press"])
          + plainRow(20, textID: 21, "Row 1", y: 44.0) + [
            // Detached header node not mounted in any parent (`superview == nil`).
            ["op": "create", "id": 90, "kind": "view", "props": ["semanticTag": "header"]],
            ["op": "children", "id": 11, "ids": [12, 14]],
            ["op": "children", "id": 10, "ids": [11]],
            ["op": "children", "id": 5, "ids": [10, 20]],
            ["op": "children", "id": 3, "ids": [4]],
            ["op": "children", "id": 2, "ids": [3, 5]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 390.0, "h": 844.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 390.0, "h": 844.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 390.0, "h": 44.0],
            ["op": "frame", "id": 5, "x": 0.0, "y": 44.0, "w": 390.0, "h": 800.0],
            ["op": "frame", "id": 10, "x": 0.0, "y": 0.0, "w": 390.0, "h": 44.0],
            ["op": "frame", "id": 11, "x": 0.0, "y": 0.0, "w": 390.0, "h": 44.0],
            ["op": "content", "id": 5, "w": 390.0, "h": 1200.0],
        ], segments: [segmented(11, [12, 14])]))

        var splitFill = wireBatch(plainRow(30, textID: 31, "Row 2", y: 88.0) + [
            ["op": "children", "id": 5, "ids": [10, 20, 30]],
            ["op": "content", "id": 5, "w": 390.0, "h": 1400.0],
        ])
        splitFill.splitChanged = true
        XCTAssertFalse(p.onlyListRows(splitFill), "splitChanged must reject rows-only shortcut")
        let navBefore = p.navigationHost.syncCalls
        p.apply(splitFill)
        XCTAssertEqual(p.navigationHost.syncCalls, navBefore + 1, "splitChanged batch must run navigation.sync")

        // Detached projected node placed into a newly created parent (`views[40] == nil`).
        XCTAssertNil(p.views[90]?.superview)
        let mountDetached = wireBatch([
            ["op": "create", "id": 40, "kind": "view"],
            ["op": "children", "id": 40, "ids": [90]],
            ["op": "children", "id": 5, "ids": [10, 20, 30, 40]],
        ])
        XCTAssertFalse(p.onlyListRows(mountDetached), "placing detached projected header into new parent must reject rows-only")
    }

    /// A route's top and bottom scrollers are the kernel's (`edgeScrollers`, LLP 1123 rule 4). Moving
    /// an unnamed automatic content scroller is rows-only while its registration holds; the batch
    /// that changes the registration syncs navigation and takes the title's scroller away. Each
    /// batch leaves the projection a full sync gives.
    func testMovingTheAutomaticContentScrollerSyncsNavigationOnlyWithANewEdgeRegistration() throws {
        let (sessionA, windowA) = hostedSession("auto-scroller-frame")
        let (sessionO, windowO) = hostedSession("auto-scroller-frame-oracle")
        defer { sessionA.destroy(); sessionO.destroy(); windowA.isHidden = true; windowO.isHidden = true }
        let actual = sessionA.presenter, oracle = sessionO.presenter
        func step(_ ops: [[String: Any]], syncs: Bool, _ label: String, line: UInt = #line) {
            let navBefore = actual.navigationHost.syncCalls
            actual.apply(wireBatch(ops))
            let batch = wireBatch(ops)
            oracle.apply(batch); oracle.navigationHost.sync(batch)
            XCTAssertEqual(actual.navigationHost.syncCalls > navBefore, syncs, label, line: line)
            let a = captureSnapshot(actual, groups: [], members: [:], invokers: [], contexts: [], popovers: [])
            let o = captureSnapshot(oracle, groups: [], members: [:], invokers: [], contexts: [], popovers: [])
            XCTAssertEqual(a, o, "diverged from full sync at \(label)", line: line)
        }

        step([
            ["op": "collections", "items": [snapshot(5, revision: 1)]],
            ["op": "create", "id": 1, "kind": "view", "props": ["navigationBack": "back", "navigationKey": "home"]],
            ["op": "create", "id": 2, "kind": "view", "props": ["navigationKey": "home"]],
            ["op": "create", "id": 3, "kind": "view", "props": ["semanticTag": "header"]],
            ["op": "create", "id": 4, "kind": "text", "props": ["semanticTag": "h1", "accessibilityRole": "heading", "accessibilityHeadingLevel": "1", "text": "Home"]],
            ["op": "create", "id": 5, "kind": "list", "style": ["overflow_y": "scroll"]],
        ] + plainRow(10, textID: 11, "Row 0", y: 0.0) + [
            ["op": "children", "id": 3, "ids": [4]],
            ["op": "children", "id": 5, "ids": [10]],
            ["op": "children", "id": 2, "ids": [3, 5]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 390.0, "h": 844.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 390.0, "h": 844.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 390.0, "h": 44.0],
            ["op": "frame", "id": 5, "x": 0.0, "y": 0.0, "w": 390.0, "h": 844.0],
            ["op": "content", "id": 5, "w": 390.0, "h": 1400.0],
            ["op": "edgeScrollers", "id": 2, "edges": [5, 5]],
        ], syncs: true, "mount")
        XCTAssertEqual(actual.navigationHost.observation()["contentScroller"] as? Int, 5)
        XCTAssertEqual(actual.navigationHost.observation()["collapseScroller"] as? Int, 5)

        step(plainRow(20, textID: 21, "Row 1", y: 44.0) + [
            ["op": "children", "id": 5, "ids": [10, 20]],
            ["op": "content", "id": 5, "w": 390.0, "h": 1444.0],
        ], syncs: false, "plain fill")
        step([["op": "frame", "id": 5, "x": 0.0, "y": 40.0, "w": 390.0, "h": 804.0]],
             syncs: false, "moving the scroller while the kernel keeps its registration")
        XCTAssertEqual(actual.navigationHost.observation()["collapseScroller"] as? Int, 5)
        step([
            ["op": "frame", "id": 5, "x": 0.0, "y": 60.0, "w": 390.0, "h": 784.0],
            ["op": "edgeScrollers", "id": 2, "edges": [NSNull(), 5]],
        ], syncs: true, "moving the scroller off the top edge's registration")
        XCTAssertTrue(actual.navigationHost.observation()["collapseScroller"] is NSNull)
        XCTAssertTrue(actual.navigationHost.activeRoute?.edgeScroll === actual.views[5], "the bottom edge keeps the scroller")
    }

    /// `aria-labelledby` targets (both views and inline text runs) referenced by a
    /// segment/radio or custom menu invoker must be tracked in `readWatch` / `menuWatch`
    /// so editing them runs segment/menu sync and matches a full-sync oracle.
    func testAriaLabelledByTargetInSiblingRowSyncsSegmentsAndMenus() throws {
        if ExactEnv.agentPaints { throw XCTSkip("UIKit menus are disabled while agent paints") }
        let (sessionA, windowA) = hostedSession("labelledby-actual")
        let (sessionO, windowO) = hostedSession("labelledby-oracle")
        defer {
            sessionA.destroy(); sessionO.destroy()
            windowA.isHidden = true; windowO.isHidden = true
        }
        let actual = sessionA.presenter, oracle = sessionO.presenter
        let segA = try XCTUnwrap(actual.segments as? SegmentHost)

        let mount: [[String: Any]] = [
            ["op": "collections", "items": [snapshot(5, revision: 1)]],
            ["op": "create", "id": 1, "kind": "view", "props": ["navigationBack": "back", "navigationKey": "diary"]],
            ["op": "create", "id": 2, "kind": "view", "props": ["navigationKey": "diary", "navigationScroll": "diary-list"]],
            ["op": "create", "id": 3, "kind": "view", "props": ["semanticTag": "header"]],
            ["op": "create", "id": 4, "kind": "text", "props": ["semanticTag": "h1", "text": "Diary"]],
            ["op": "create", "id": 5, "kind": "list", "props": ["id": "diary-list"], "style": ["overflow_y": "scroll"]],
            // Row 0 (10): radiogroup whose radios use `aria-labelledby` pointing into Row 1.
            ["op": "create", "id": 10, "kind": "view"],
            ["op": "create", "id": 11, "kind": "view", "props": ["accessibilityRole": "radiogroup"]],
        ] + labelButton(12, textID: 13, "Eaten", props: ["accessibilityRole": "radio", "accessibilityChecked": "true", "accessibilityLabelledBy": "radio-lbl"], handlers: ["press"])
          + labelButton(14, textID: 15, "Planned", props: ["accessibilityRole": "radio", "accessibilityChecked": "false", "accessibilityLabelledBy": "inline-radio-lbl"], handlers: ["press"]) + [
            // Row 1 (20): label targets for the radiogroup (a text view + an inline text run).
            ["op": "create", "id": 20, "kind": "view"],
            ["op": "create", "id": 21, "kind": "text", "props": ["id": "radio-lbl", "text": "Eaten Today"]],
            ["op": "create", "id": 22, "kind": "text"],
            // Row 2 (30): custom menu invokers (high IDs avoid embedded-plan face lookup) whose names come from Row 3.
            ["op": "create", "id": 30, "kind": "view"],
            ["op": "create", "id": 5031, "kind": "button", "props": ["popovertarget": "row-menu", "accessibilityLabelledBy": "menu-lbl"]],
            ["op": "create", "id": 5032, "kind": "button", "props": ["popovertarget": "row-menu", "accessibilityLabelledBy": "inline-menu-lbl"]],
            ["op": "create", "id": 35, "kind": "view", "props": ["id": "row-menu", "popover": "auto", "accessibilityRole": "menu"]],
        ] + labelButton(36, textID: 37, "Copy", props: ["popovertarget": "row-menu", "popovertargetaction": "hide"], handlers: ["press"]) + [
            // Row 3 (40): label targets for the menu invokers (a text view + an inline text run).
            ["op": "create", "id": 40, "kind": "view"],
            ["op": "create", "id": 41, "kind": "text", "props": ["id": "menu-lbl", "text": "Meal Menu"]],
            ["op": "create", "id": 42, "kind": "text"],
        ] + plainRow(50, textID: 51, "Oats", y: 176.0) + [
            ["op": "children", "id": 11, "ids": [12, 14]],
            ["op": "children", "id": 10, "ids": [11]],
            ["op": "children", "id": 20, "ids": [21, 22]],
            ["op": "children", "id": 35, "ids": [36]],
            ["op": "children", "id": 30, "ids": [5031, 5032, 35]],
            ["op": "children", "id": 40, "ids": [41, 42]],
            ["op": "children", "id": 5, "ids": [10, 20, 30, 40, 50]],
            ["op": "children", "id": 3, "ids": [4]],
            ["op": "children", "id": 2, "ids": [3, 5]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 390.0, "h": 844.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 390.0, "h": 844.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 390.0, "h": 44.0],
            ["op": "frame", "id": 5, "x": 0.0, "y": 44.0, "w": 390.0, "h": 800.0],
            ["op": "frame", "id": 10, "x": 0.0, "y": 0.0, "w": 390.0, "h": 44.0],
            ["op": "frame", "id": 11, "x": 0.0, "y": 0.0, "w": 390.0, "h": 44.0],
            ["op": "frame", "id": 30, "x": 0.0, "y": 88.0, "w": 390.0, "h": 44.0],
            ["op": "frame", "id": 5031, "x": 0.0, "y": 0.0, "w": 120.0, "h": 44.0],
            ["op": "frame", "id": 5032, "x": 130.0, "y": 0.0, "w": 120.0, "h": 44.0],
            ["op": "content", "id": 5, "w": 390.0, "h": 1400.0],
        ]

        func step(_ ops: [[String: Any]], segments: [[String: Any]]? = nil,
                  expectNav: Bool? = nil, expectSeg: Bool? = nil, expectMenu: Bool? = nil,
                  _ label: String, file: StaticString = #filePath, line: UInt = #line) {
            let bA = segments.map { wireBatch(ops, segments: $0) } ?? wireBatch(ops)
            let bO = segments.map { wireBatch(ops, segments: $0) } ?? wireBatch(ops)
            let n0 = actual.navigationHost.syncCalls, s0 = segA.syncCount, m0 = actual.menus.kept.syncCount
            actual.apply(bA)
            oracle.apply(bO); oracle.navigationHost.sync(bO); oracle.segments.sync(); oracle.menus.sync(); oracle.menus.updateKeptMenu()
            if let expectNav { XCTAssertEqual(actual.navigationHost.syncCalls > n0, expectNav, "nav: \(label)", file: file, line: line) }
            if let expectSeg { XCTAssertEqual(segA.syncCount > s0, expectSeg, "seg: \(label)", file: file, line: line) }
            if let expectMenu { XCTAssertEqual(actual.menus.kept.syncCount > m0, expectMenu, "menu: \(label)", file: file, line: line) }
            let snapA = captureSnapshot(actual, groups: [11], members: [11: [12, 14]], invokers: [5031, 5032], contexts: [], popovers: [35])
            let snapO = captureSnapshot(oracle, groups: [11], members: [11: [12, 14]], invokers: [5031, 5032], contexts: [], popovers: [35])
            XCTAssertEqual(snapA, snapO, "oracle mismatch: \(label)", file: file, line: line)
        }

        step(mount, segments: [segmented(11, [12, 14])], "initial")
        // The inline label runs, once their paragraphs are mounted.
        step([
            ["op": "paragraph", "id": 22, "runs": [["id": 23, "parent": 22, "paint": true, "props": ["id": "inline-radio-lbl", "text": "Planned Today"], "style": [:]]]],
            ["op": "paragraph", "id": 42, "runs": [["id": 43, "parent": 42, "paint": true, "props": ["id": "inline-menu-lbl", "text": "Inline Menu"], "style": [:]]]],
        ], expectNav: true, expectSeg: true, expectMenu: true, "inline label runs")
        let ctrl = try XCTUnwrap(segA.control(of: 11) as? LabelledSegmentedControl)
        XCTAssertEqual(ctrl.segmentLabels, ["Eaten Today", "Planned Today"])
        XCTAssertEqual(actual.views[5031]?.subviews.compactMap { $0 as? MenuButton }.first?.accessibilityLabel, "Meal Menu")
        XCTAssertEqual(actual.views[5032]?.subviews.compactMap { $0 as? MenuButton }.first?.accessibilityLabel, "Inline Menu")

        // Filling and editing plain rows strictly after watched rows 0..3 runs 0 syncs.
        step(plainRow(60, textID: 61, "Eggs", y: 220.0) + [
            ["op": "children", "id": 5, "ids": [10, 20, 30, 40, 50, 60]],
            ["op": "content", "id": 5, "w": 390.0, "h": 1600.0],
        ], expectNav: false, expectSeg: false, expectMenu: false, "fill below labelledBy rows")
        step([["op": "props", "id": 51, "set": ["text": "Steel-Cut Oats"]]],
             expectNav: false, expectSeg: false, expectMenu: false, "edit plain row below labelledBy rows")

        // Editing the radio's `aria-labelledby` view target and inline run target in Row 1 runs segment sync.
        step([["op": "props", "id": 21, "set": ["text": "Consumed Today"]]],
             expectNav: true, expectSeg: true, "edit radio aria-labelledby target view")
        XCTAssertEqual(ctrl.segmentLabels[0], "Consumed Today")

        step([["op": "paragraph", "id": 22, "runs": [["id": 23, "parent": 22, "paint": true, "props": ["id": "inline-radio-lbl", "text": "Scheduled Today"], "style": [:]]]]],
             expectNav: true, expectSeg: true, "edit radio aria-labelledby inline run")
        XCTAssertEqual(ctrl.segmentLabels[1], "Scheduled Today")

        // Editing the menu invoker's `aria-labelledby` view target and inline run target in Row 3 runs menu sync only.
        step([["op": "props", "id": 41, "set": ["text": "Dinner Menu"]]],
             expectNav: false, expectSeg: false, expectMenu: true, "edit menu aria-labelledby target view")
        XCTAssertEqual(actual.views[5031]?.subviews.compactMap { $0 as? MenuButton }.first?.accessibilityLabel, "Dinner Menu")

        step([["op": "paragraph", "id": 42, "runs": [["id": 43, "parent": 42, "paint": true, "props": ["id": "inline-menu-lbl", "text": "Updated Inline Menu"], "style": [:]]]]],
             expectNav: false, expectSeg: false, expectMenu: true, "edit menu aria-labelledby inline run")
        XCTAssertEqual(actual.views[5032]?.subviews.compactMap { $0 as? MenuButton }.first?.accessibilityLabel, "Updated Inline Menu")
    }

    /// A `.present` op that promotes a `FlatLeaf` inside a menu popover (or inside a
    /// button of a popover scroll) makes the popover non-menu-shaped and must run
    /// `MenuHost.sync()`, dropping the stale `MenuButton`.
    func testPresentPromotingFlatLeafInMenuRowSyncsMenus() throws {
        if ExactEnv.agentPaints { throw XCTSkip("UIKit menus are disabled while agent paints") }
        let (session, window) = hostedSession("present-flat-menu")
        defer { session.destroy(); window.isHidden = true }
        let p = session.presenter

        let flatStyle: [String: Any] = ["width": 10.0, "height": 10.0, "background_color": [[0, 0, 0, 0], [255, 0, 0, 255]]]
        p.apply(wireBatch([
            ["op": "collections", "items": [snapshot(5, revision: 1)]],
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 5, "kind": "list", "style": ["overflow_y": "scroll"]],
            // Row 0 (10): invoker 11 + popover 15 holding button 16 and flat leaf 26.
            ["op": "create", "id": 10, "kind": "view"],
            ["op": "create", "id": 15, "kind": "view", "props": ["id": "flat-menu", "popover": "auto"]],
            ["op": "create", "id": 26, "kind": "view", "style": flatStyle],
        ] + labelButton(11, textID: 12, "Actions", props: ["popovertarget": "flat-menu"])
          + labelButton(16, textID: 17, "Copy", props: ["popovertarget": "flat-menu", "popovertargetaction": "hide"], handlers: ["press"]) + [
            // Plain row 20 holding flat leaf 28.
            ["op": "create", "id": 20, "kind": "view"],
            ["op": "create", "id": 28, "kind": "view", "style": flatStyle],
            // Popover scroll 50 holding menu button 51 which holds flat leaf 56, invoked by 53.
            ["op": "create", "id": 50, "kind": "scroll", "props": ["id": "pop-scroll", "popover": "auto"]],
            ["op": "create", "id": 51, "kind": "button", "props": ["popovertarget": "pop-scroll", "popovertargetaction": "hide"], "handlers": ["press"]],
            ["op": "create", "id": 52, "kind": "text", "props": ["text": "Item"]],
            ["op": "create", "id": 56, "kind": "view", "style": flatStyle],
        ] + labelButton(53, textID: 54, "Open Scroll", props: ["popovertarget": "pop-scroll"]) + [
            ["op": "children", "id": 15, "ids": [16, 26]],
            ["op": "children", "id": 10, "ids": [11, 15]],
            ["op": "children", "id": 20, "ids": [28]],
            ["op": "children", "id": 5, "ids": [10, 20]],
            ["op": "children", "id": 51, "ids": [52, 56]],
            ["op": "children", "id": 50, "ids": [51]],
            ["op": "children", "id": 1, "ids": [5, 50, 53]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 390.0, "h": 844.0],
            ["op": "frame", "id": 5, "x": 0.0, "y": 0.0, "w": 390.0, "h": 700.0],
            ["op": "frame", "id": 11, "x": 0.0, "y": 0.0, "w": 120.0, "h": 44.0],
            ["op": "frame", "id": 53, "x": 0.0, "y": 720.0, "w": 120.0, "h": 44.0],
            ["op": "content", "id": 5, "w": 390.0, "h": 1200.0],
        ]))
        XCTAssertTrue(p.flats.isFlat(26))
        XCTAssertTrue(p.flats.isFlat(28))
        XCTAssertTrue(p.flats.isFlat(56))
        XCTAssertTrue(try XCTUnwrap(p.views[11]).subviews.contains { $0 is MenuButton })
        XCTAssertTrue(try XCTUnwrap(p.views[53]).subviews.contains { $0 is MenuButton })

        // Promoting flat leaf 28 in plain row 20 skips MenuHost.sync().
        var menus = p.menus.kept.syncCount
        p.apply(wireBatch([["op": "present", "id": 28, "property": "translate", "x": 8.0, "y": 0.0, "w": 0.0, "h": 0.0]]))
        XCTAssertEqual(p.menus.kept.syncCount, menus, "promoting flat leaf in plain row skips menus.sync()")

        // Promoting flat leaf 26 inside row 0's popover breaks menuShaped and must run MenuHost.sync().
        menus = p.menus.kept.syncCount
        p.apply(wireBatch([["op": "present", "id": 26, "property": "translate", "x": 10.0, "y": 0.0, "w": 0.0, "h": 0.0]]))
        XCTAssertEqual(p.menus.kept.syncCount, menus + 1, "promoting flat leaf in menu popover must run menus.sync()")
        XCTAssertNotNil(p.views[26])
        XCTAssertFalse(try XCTUnwrap(p.views[11]).subviews.contains { $0 is MenuButton }, "stale MenuButton must be dropped")

        // Promoting flat leaf 56 inside popover scroll's menu button breaks menuShaped and must run MenuHost.sync().
        menus = p.menus.kept.syncCount
        p.apply(wireBatch([["op": "present", "id": 56, "property": "translate", "x": 10.0, "y": 0.0, "w": 0.0, "h": 0.0]]))
        XCTAssertEqual(p.menus.kept.syncCount, menus + 1, "promoting flat leaf in popover scroll button must run menus.sync()")
        XCTAssertNotNil(p.views[56])
        XCTAssertFalse(try XCTUnwrap(p.views[53]).subviews.contains { $0 is MenuButton }, "stale MenuButton on scroll popover must be dropped")
    }

    /// A fixed-position radiogroup that is a direct child of a virtualized list is
    /// lifted into `FixedOverlay` outside `list.container`. Its authored index must
    /// still be resolved so fills and retires below it take the rows-only fast path.
    func testFixedPositionRadiogroupDirectChildOfListKeepsRowsOnlyFastPath() throws {
        let (session, window) = hostedSession("fixed-direct-radiogroup")
        defer { session.destroy(); window.isHidden = true }
        let p = session.presenter
        let segHost = try XCTUnwrap(p.segments as? SegmentHost)

        p.apply(wireBatch([
            ["op": "collections", "items": [snapshot(5, revision: 1)]],
            ["op": "create", "id": 1, "kind": "view", "props": ["navigationBack": "back"]],
            ["op": "create", "id": 2, "kind": "view", "props": ["navigationKey": "diary", "navigationScroll": "diary-list"]],
            ["op": "create", "id": 3, "kind": "view", "props": ["semanticTag": "header"]],
            ["op": "create", "id": 4, "kind": "text", "props": ["semanticTag": "h1", "text": "Diary"]],
            ["op": "create", "id": 5, "kind": "list", "props": ["id": "diary-list"], "style": ["overflow_y": "scroll"]],
            // Direct list child 10 lifted into `FixedOverlay` (`viewport:5`).
            ["op": "create", "id": 10, "kind": "view", "props": ["accessibilityRole": "radiogroup", "fixedHost": "viewport:5"]],
        ] + labelButton(12, textID: 13, "Eaten", props: ["accessibilityRole": "radio", "accessibilityChecked": "true"], handlers: ["press"])
          + labelButton(14, textID: 15, "Planned", props: ["accessibilityRole": "radio", "accessibilityChecked": "false"], handlers: ["press"])
          + plainRow(20, textID: 21, "Food 0", y: 44.0) + [
            ["op": "children", "id": 10, "ids": [12, 14]],
            ["op": "children", "id": 5, "ids": [10, 20]],
            ["op": "children", "id": 3, "ids": [4]],
            ["op": "children", "id": 2, "ids": [3, 5]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 390.0, "h": 844.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 390.0, "h": 844.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 390.0, "h": 44.0],
            ["op": "frame", "id": 5, "x": 0.0, "y": 44.0, "w": 390.0, "h": 800.0],
            ["op": "frame", "id": 10, "x": 0.0, "y": 44.0, "w": 390.0, "h": 44.0],
            ["op": "content", "id": 5, "w": 390.0, "h": 1400.0],
        ], segments: [segmented(10, [12, 14])]))
        let fixedGroup = try XCTUnwrap(p.views[10])
        XCTAssertTrue(p.fixedOverlay.isLifted(fixedGroup), "radiogroup must be lifted into FixedOverlay")
        XCTAssertFalse(fixedGroup.superview === p.views[5]?.container)

        let navBefore = p.navigationHost.syncCalls, segBefore = segHost.syncCount, menuBefore = p.menus.kept.syncCount
        let buildsBefore = p.listRowDependencyBuilds
        var liveRows = [10, 20]
        for i in 1...4 {
            let rowID = 100 + i * 2
            liveRows.append(rowID)
            p.apply(wireBatch(plainRow(rowID, textID: rowID + 1, "Food \(i)", y: Double(44 * (i + 1))) + [
                ["op": "children", "id": 5, "ids": liveRows],
                ["op": "content", "id": 5, "w": 390.0, "h": Double(1400 + i * 44)],
            ]))
            XCTAssertNotNil(p.listRowDependencies, "fill \(i) should keep listRowDependencies")
        }
        let retired = liveRows.removeLast()
        p.apply(wireBatch([
            ["op": "destroy", "id": retired + 1], ["op": "destroy", "id": retired],
            ["op": "children", "id": 5, "ids": liveRows],
        ]))
        XCTAssertEqual(p.navigationHost.syncCalls - navBefore, 0, "fills/retires below fixed radiogroup run 0 nav syncs")
        XCTAssertEqual(segHost.syncCount - segBefore, 0, "fills/retires below fixed radiogroup run 0 segment syncs")
        XCTAssertEqual(p.menus.kept.syncCount - menuBefore, 0, "fills/retires below fixed radiogroup run 0 menu syncs")
        XCTAssertEqual(p.listRowDependencyBuilds - buildsBefore, 1, "dependencies built once across fills")

        // Dropping or reordering the fixed radiogroup still triggers sync.
        let navDrop = p.navigationHost.syncCalls, segDrop = segHost.syncCount
        p.apply(wireBatch([["op": "children", "id": 5, "ids": Array(liveRows.dropFirst())]]))
        XCTAssertEqual(p.navigationHost.syncCalls, navDrop + 1)
        XCTAssertEqual(segHost.syncCount, segDrop + 1)
    }

    /// Moving 150 plain children from one deep nested container into another scroll
    /// walks their shared source ancestry once for navigation, zero times for menus on
    /// a menu-free page, and once for menus when the page holds menus.
    func testMovingManyPlainChildrenBetweenScrollsCachesSharedSourceAncestry() throws {
        let p = Presenter()
        defer { p.reset() }
        var ops: [[String: Any]] = [
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 5001, "kind": "scroll", "style": ["overflow_y": "scroll"]],
            ["op": "create", "id": 5002, "kind": "scroll", "style": ["overflow_y": "scroll"]],
            ["op": "create", "id": 5030, "kind": "view"],
        ]
        // 12-deep nested chain 5010 -> 5011 -> ... -> 5021 inside scroll 5001.
        // A label keeps each box a view (an empty one is made a flat leaf, which no walk visits).
        for id in 5010...5021 { ops.append(["op": "create", "id": id, "kind": "view", "props": ["accessibilityLabel": "\(id)"]]) }
        let movedIDs = Array(6000..<6150)
        for id in movedIDs { ops.append(["op": "create", "id": id, "kind": "view", "props": ["accessibilityLabel": "\(id)"]]) }
        for id in 5010..<5021 { ops.append(["op": "children", "id": id, "ids": [id + 1]]) }
        ops += [
            ["op": "children", "id": 5021, "ids": movedIDs],
            ["op": "children", "id": 5001, "ids": [5010]],
            ["op": "children", "id": 5002, "ids": [5030]],
            ["op": "children", "id": 1, "ids": [5001, 5002]],
            ["op": "roots", "ids": [1]],
        ]
        p.apply(wireBatch(ops))
        XCTAssertTrue(movedIDs.allSatisfy { p.views[UInt32($0)] != nil } && p.views[5021] != nil)

        let moveBatch = wireBatch([["op": "children", "id": 5002, "ids": [5030] + movedIDs]])
        p.listRowDependencies = nil
        let free = p.classifyListRows(moveBatch)
        XCTAssertTrue(free.rowsOnly && free.skipsMenus)
        let deps = try XCTUnwrap(p.listRowDependencies)
        // Uncached: 150 * 13 = 1950 steps. Cached: 13 + 149 = 162 steps (zero menu detach walks on a menu-free page).
        XCTAssertLessThan(deps.detachWalkSteps, 200, "shared source ancestry must be cached across moved children (got \(deps.detachWalkSteps))")

        // Now add a menu in row 0 of scroll 5001 before 5010 and repeat: menu walk is cached too.
        p.apply(wireBatch([
            ["op": "create", "id": 5040, "kind": "view"],
            ["op": "create", "id": 5041, "kind": "button", "props": ["popovertarget": "m1"]],
            ["op": "create", "id": 5042, "kind": "view", "props": ["id": "m1", "popover": "auto"]],
            ["op": "children", "id": 5040, "ids": [5041, 5042]],
            ["op": "children", "id": 5001, "ids": [5040, 5010]],
        ]))
        p.listRowDependencies = nil
        let withMenu = p.classifyListRows(moveBatch)
        XCTAssertTrue(withMenu.rowsOnly && withMenu.skipsMenus)
        let depsWithMenu = try XCTUnwrap(p.listRowDependencies)
        // Nav + menu together: 162 + 162 = 324 steps instead of 3900 uncached.
        XCTAssertLessThan(depsWithMenu.detachWalkSteps, 400, "nav and menu detach walks must cache shared source ancestry (got \(depsWithMenu.detachWalkSteps))")
    }

    /// Reparenting a plain child out of a header-invoked popover into an ordinary row makes
    /// the popover menu-shaped and must sync navigation; editing an `aria-labelledby` target
    /// referenced by a bottom-toolbar button must also sync navigation.
    func testHeaderPopoverReparentingAndBottomToolbarLabelSyncNavigation() throws {
        if ExactEnv.agentPaints { throw XCTSkip("UIKit bars and menus are disabled while agent paints") }
        let (session, window) = hostedSession("header-pop-and-bottom-toolbar")
        defer { session.destroy(); window.isHidden = true }
        let p = session.presenter

        let mount: [[String: Any]] = [
            ["op": "collections", "items": [snapshot(5, revision: 1)]],
            ["op": "create", "id": 1, "kind": "view", "props": ["navigationBack": "back", "navigationKey": "diary"]],
            ["op": "create", "id": 2, "kind": "view", "props": ["navigationKey": "diary", "navigationScroll": "diary-list"]],
            ["op": "create", "id": 3, "kind": "view", "props": ["semanticTag": "header"]],
            ["op": "create", "id": 4, "kind": "text", "props": ["semanticTag": "h1", "accessibilityRole": "heading", "accessibilityHeadingLevel": "1", "text": "Diary"]],
            // Bottom toolbar directly under route 2 with a button labelled by a node in row 3.
            ["op": "create", "id": 6, "kind": "view", "props": ["toolbarPlacement": "bottom", "accessibilityRole": "toolbar"]],
            ["op": "create", "id": 7, "kind": "button", "props": ["accessibilityLabelledBy": "meal-name"], "handlers": ["press"]],
            ["op": "create", "id": 8, "kind": "text", "props": ["text": "Log"]],
            ["op": "create", "id": 5, "kind": "list", "props": ["id": "diary-list"], "style": ["overflow_y": "scroll"]],
            // Row 0 (10): radiogroup
            ["op": "create", "id": 10, "kind": "view"],
            ["op": "create", "id": 11, "kind": "view", "props": ["accessibilityRole": "radiogroup"]],
            // Row 1 (20): popover invoked by header button 40, holding button 26 + plain text 27 (non-menu-shaped).
            ["op": "create", "id": 20, "kind": "view"],
            ["op": "create", "id": 25, "kind": "view", "props": ["id": "hdr-pop", "popover": "auto"]],
            ["op": "create", "id": 27, "kind": "text", "props": ["text": "Not a button"]],
            // Row 3 (35): label target for bottom toolbar button 7.
            ["op": "create", "id": 35, "kind": "view"],
            ["op": "create", "id": 36, "kind": "text", "props": ["id": "meal-name", "text": "Breakfast"]],
        ] + labelButton(40, textID: 41, "More", props: ["popovertarget": "hdr-pop"])
          + labelButton(12, textID: 13, "Eaten", props: ["accessibilityRole": "radio", "accessibilityChecked": "true"], handlers: ["press"])
          + labelButton(14, textID: 15, "Planned", props: ["accessibilityRole": "radio", "accessibilityChecked": "false"], handlers: ["press"])
          + labelButton(26, textID: 28, "Copy", props: ["popovertarget": "hdr-pop", "popovertargetaction": "hide"], handlers: ["press"])
          + plainRow(30, textID: 31, "Oats", y: 88.0)
          + plainRow(38, textID: 39, "Eggs", y: 176.0) + [
            ["op": "children", "id": 7, "ids": [8]],
            ["op": "children", "id": 6, "ids": [7]],
            ["op": "children", "id": 11, "ids": [12, 14]],
            ["op": "children", "id": 10, "ids": [11]],
            ["op": "children", "id": 25, "ids": [26, 27]],
            ["op": "children", "id": 20, "ids": [25]],
            ["op": "children", "id": 35, "ids": [36]],
            ["op": "children", "id": 5, "ids": [10, 20, 30, 35, 38]],
            ["op": "children", "id": 3, "ids": [4, 40]],
            ["op": "children", "id": 2, "ids": [3, 5, 6]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 390.0, "h": 844.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 390.0, "h": 844.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 390.0, "h": 44.0],
            ["op": "frame", "id": 5, "x": 0.0, "y": 44.0, "w": 390.0, "h": 756.0],
            ["op": "frame", "id": 6, "x": 0.0, "y": 800.0, "w": 390.0, "h": 44.0],
            ["op": "content", "id": 5, "w": 390.0, "h": 1400.0],
        ]
        p.apply(wireBatch(mount, segments: [segmented(11, [12, 14])]))
        let route = try XCTUnwrap(p.navigationHost.activeRoute)
        XCTAssertNil(route.barItemsMade[40]?.bar.menu, "header button starts non-menu while popover holds plain text")
        XCTAssertEqual(route.bottomToolbar?.barItemsMade[7]?.bar.accessibilityLabel, "Breakfast")

        // Plain row 38 below all watched rows skips navigation sync.
        var navBefore = p.navigationHost.syncCalls
        p.apply(wireBatch([["op": "props", "id": 39, "set": ["text": "Poached Eggs"]]]))
        XCTAssertEqual(p.navigationHost.syncCalls, navBefore, "plain row below bottom-toolbar label row skips nav sync")

        // 1. Move plain text 27 out of header-invoked popover 25 into ordinary row 30: must run nav sync.
        navBefore = p.navigationHost.syncCalls
        p.apply(wireBatch([["op": "children", "id": 30, "ids": [31, 27]]]))
        XCTAssertEqual(p.navigationHost.syncCalls, navBefore + 1, "reparenting out of header-invoked popover must run nav sync")
        XCTAssertNotNil(route.barItemsMade[40]?.bar.menu, "header button must become pull-down menu once popover is menu-shaped")

        // 2. Edit `aria-labelledby` target 36 referenced by bottom toolbar button 7: must run nav sync.
        navBefore = p.navigationHost.syncCalls
        p.apply(wireBatch([["op": "props", "id": 36, "set": ["text": "Dinner"]]]))
        XCTAssertEqual(p.navigationHost.syncCalls, navBefore + 1, "editing bottom-toolbar aria-labelledby target must run nav sync")
        XCTAssertEqual(route.bottomToolbar?.barItemsMade[7]?.bar.accessibilityLabel, "Dinner")
    }

    /// A custom menu invoker whose `aria-labelledby` target contains a list syncs menus when
    /// a row of that list changes. While an ordinary UIKit pull-down (`kept.keeps == false`)
    /// is presenting in row 0, a fill below it still runs `MenuHost.sync`; after dismissal,
    /// fills below it skip menus again.
    func testMenuLabelTargetHoldingListAndOpenPullDownSyncMenus() throws {
        if ExactEnv.agentPaints { throw XCTSkip("UIKit menus are disabled while agent paints") }
        let (session, window) = hostedSession("menu-label-container-and-open-pulldown")
        defer { session.destroy(); window.isHidden = true }
        let p = session.presenter

        // Part 1: `<view id="list-lbl">` contains `<list 5>` (radiogroup in row 0, text in row 1).
        let mount1: [[String: Any]] = [
            ["op": "collections", "items": [snapshot(5, revision: 1)]],
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 80, "kind": "view", "props": ["id": "list-lbl"]],
            ["op": "create", "id": 5, "kind": "list", "style": ["overflow_y": "scroll"]],
            ["op": "create", "id": 10, "kind": "view"],
            ["op": "create", "id": 11, "kind": "view", "props": ["accessibilityRole": "radiogroup"]],
            ["op": "create", "id": 5081, "kind": "button", "props": ["popovertarget": "m-pop", "accessibilityLabelledBy": "list-lbl"]],
            ["op": "create", "id": 85, "kind": "view", "props": ["id": "m-pop", "popover": "auto", "accessibilityRole": "menu"]],
        ] + labelButton(12, textID: 13, "Eaten", props: ["accessibilityRole": "radio", "accessibilityChecked": "true"], handlers: ["press"])
          + labelButton(14, textID: 15, "Planned", props: ["accessibilityRole": "radio", "accessibilityChecked": "false"], handlers: ["press"])
          + plainRow(20, textID: 21, "Initial", y: 44.0)
          + labelButton(86, textID: 87, "Copy", props: ["popovertarget": "m-pop", "popovertargetaction": "hide"], handlers: ["press"]) + [
            ["op": "children", "id": 11, "ids": [12, 14]],
            ["op": "children", "id": 10, "ids": [11]],
            ["op": "children", "id": 5, "ids": [10, 20]],
            ["op": "children", "id": 80, "ids": [5]],
            ["op": "children", "id": 85, "ids": [86]],
            ["op": "children", "id": 1, "ids": [80, 5081, 85]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 390.0, "h": 844.0],
            ["op": "frame", "id": 80, "x": 0.0, "y": 0.0, "w": 390.0, "h": 600.0],
            ["op": "frame", "id": 5, "x": 0.0, "y": 0.0, "w": 390.0, "h": 600.0],
            ["op": "frame", "id": 5081, "x": 0.0, "y": 620.0, "w": 160.0, "h": 44.0],
            ["op": "content", "id": 5, "w": 390.0, "h": 1200.0],
        ]
        p.apply(wireBatch(mount1, segments: [segmented(11, [12, 14])]))
        let menuBtn = try XCTUnwrap(p.views[5081]?.subviews.compactMap { $0 as? MenuButton }.first)
        XCTAssertTrue(menuBtn.accessibilityLabel?.contains("Initial") == true)

        let navBefore = p.navigationHost.syncCalls, menusBefore = p.menus.kept.syncCount
        p.apply(wireBatch([["op": "props", "id": 21, "set": ["text": "Renamed"]]]))
        XCTAssertEqual(p.navigationHost.syncCalls, navBefore, "nav still skips plain row inside menu-label container")
        XCTAssertEqual(p.menus.kept.syncCount, menusBefore + 1, "list under aria-labelledby target must sync menus")
        XCTAssertTrue(menuBtn.accessibilityLabel?.contains("Renamed") == true)

        // Part 2: an ordinary pull-down open in row 0, then fills below it.
        p.reset()
        let mount2: [[String: Any]] = [
            ["op": "collections", "items": [snapshot(5, revision: 1)]],
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 5, "kind": "list", "style": ["overflow_y": "scroll"]],
            ["op": "create", "id": 10, "kind": "view"],
            ["op": "create", "id": 15, "kind": "view", "props": ["id": "row0-menu", "popover": "auto", "accessibilityRole": "menu"]],
        ] + labelButton(11, textID: 12, "Actions", props: ["popovertarget": "row0-menu"])
          + labelButton(16, textID: 17, "Copy", props: ["popovertarget": "row0-menu", "popovertargetaction": "hide"], handlers: ["press"])
          + plainRow(20, textID: 21, "Meal 1", y: 44.0) + [
            ["op": "children", "id": 15, "ids": [16]],
            ["op": "children", "id": 10, "ids": [11, 15]],
            ["op": "children", "id": 5, "ids": [10, 20]],
            ["op": "children", "id": 1, "ids": [5]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 390.0, "h": 844.0],
            ["op": "frame", "id": 5, "x": 0.0, "y": 0.0, "w": 390.0, "h": 800.0],
            ["op": "frame", "id": 10, "x": 0.0, "y": 0.0, "w": 390.0, "h": 44.0],
            ["op": "frame", "id": 11, "x": 0.0, "y": 0.0, "w": 120.0, "h": 44.0],
            ["op": "content", "id": 5, "w": 390.0, "h": 1200.0],
        ]
        p.apply(wireBatch(mount2))
        let row0Btn = try XCTUnwrap(p.views[11]?.subviews.compactMap { $0 as? MenuButton }.first)
        let ix = try XCTUnwrap(row0Btn.contextMenuInteraction)
        let cfg = try XCTUnwrap(row0Btn.contextMenuInteraction(ix, configurationForMenuAtLocation: .zero))
        row0Btn.contextMenuInteraction(ix, willDisplayMenuFor: cfg, animator: nil)
        XCTAssertTrue(row0Btn.isPresentingMenu)
        XCTAssertFalse(p.menus.kept.keeps)
        XCTAssertTrue(p.menus.needsBatchSync, "a presenting pull-down requires batch menu sync")

        var menus = p.menus.kept.syncCount
        p.apply(wireBatch(plainRow(30, textID: 31, "Meal 2", y: 88.0) + [
            ["op": "children", "id": 5, "ids": [10, 20, 30]],
            ["op": "content", "id": 5, "w": 390.0, "h": 1300.0],
        ]))
        XCTAssertEqual(p.menus.kept.syncCount, menus + 1, "a fill while a pull-down is open runs MenuHost.sync")
        XCTAssertTrue(row0Btn.isPresentingMenu)

        // Dismissed, a plain fill below it skips menus again.
        row0Btn.contextMenuInteraction(ix, willEndFor: cfg, animator: nil)
        XCTAssertFalse(row0Btn.isPresentingMenu)
        XCTAssertFalse(p.menus.needsBatchSync)
        menus = p.menus.kept.syncCount
        p.apply(wireBatch(plainRow(40, textID: 41, "Meal 3", y: 132.0) + [
            ["op": "children", "id": 5, "ids": [10, 20, 30, 40]],
            ["op": "content", "id": 5, "w": 390.0, "h": 1400.0],
        ]))
        XCTAssertEqual(p.menus.kept.syncCount, menus, "plain fill after MenuButton closes skips MenuHost.sync")
    }

    /// On a route without `navigationScroll`, the content scroller is the first vertical one the
    /// search under the route finds. Rows of a list the search reads change what it finds only
    /// through a scroller: swapping two in a horizontal port, or making one, runs navigation
    /// sync, while plain fills after the last row holding one keep the rows-only path.
    func testContentScrollerSearchThroughAHorizontalPortSyncsNavigationOnlyForScrollers() throws {
        let (session, window) = hostedSession("horiz-auto-scroller")
        let (plainSession, plainWindow) = hostedSession("horiz-auto-scroller-plain")
        defer { session.destroy(); plainSession.destroy(); window.isHidden = true; plainWindow.isHidden = true }
        let p = session.presenter, q = plainSession.presenter
        // Fresh header ids: the pool handed this session's id 4 back as a vertical scroller the booted plan parked.
        func route(_ content: [Int]) -> [[String: Any]] {
            [
                ["op": "create", "id": 1, "kind": "view", "props": ["navigationBack": "back", "navigationKey": "home"]],
                ["op": "create", "id": 2, "kind": "view", "props": ["navigationKey": "home"]],
                ["op": "create", "id": 903, "kind": "view", "props": ["semanticTag": "header"]],
                ["op": "create", "id": 904, "kind": "text", "props": ["semanticTag": "h1", "text": "Home"]],
                ["op": "create", "id": 5, "kind": "scroll", "style": ["overflow_x": "scroll"]],
                ["op": "children", "id": 903, "ids": [904]],
                ["op": "children", "id": 2, "ids": [903] + content],
                ["op": "children", "id": 1, "ids": [2]],
                ["op": "roots", "ids": [1]],
                ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 390.0, "h": 844.0],
                ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 390.0, "h": 844.0],
                ["op": "frame", "id": 5, "x": 0.0, "y": 0.0, "w": 390.0, "h": 400.0],
            ]
        }
        func vertical(_ id: Int, x: Double) -> [[String: Any]] {
            [
                ["op": "create", "id": id, "kind": "scroll", "style": ["overflow_y": "scroll"]],
                ["op": "frame", "id": id, "x": x, "y": 0.0, "w": 390.0, "h": 400.0],
                ["op": "content", "id": id, "w": 390.0, "h": 1600.0],
            ]
        }
        func hatch(_ p: Presenter) -> ObjectIdentifier? { p.navigationHost.activeRoute?.projected?.scroll }

        // A radiogroup row, then two vertical scrollers, in a horizontal port.
        p.apply(wireBatch(route([5]) + vertical(20, x: 390) + vertical(30, x: 780) + [
            ["op": "create", "id": 10, "kind": "view"],
            ["op": "create", "id": 11, "kind": "view", "props": ["accessibilityRole": "radiogroup"]],
            ["op": "create", "id": 21, "kind": "view"],
        ] + labelButton(12, textID: 13, "A", props: ["accessibilityRole": "radio", "accessibilityChecked": "true"], handlers: ["press"]) + [
            ["op": "children", "id": 11, "ids": [12]],
            ["op": "children", "id": 10, "ids": [11]],
            ["op": "children", "id": 20, "ids": [21]],
            ["op": "children", "id": 5, "ids": [10, 20, 30]],
            ["op": "content", "id": 5, "w": 1170.0, "h": 400.0],
        ], segments: [segmented(11, [12])]))
        let scroll20 = try XCTUnwrap(p.views[20]?.scrollView), scroll30 = try XCTUnwrap(p.views[30]?.scrollView)
        waitFor("the route projects its first vertical scroller") { hatch(p) == ObjectIdentifier(scroll20) }

        var navBefore = p.navigationHost.syncCalls
        p.apply(wireBatch([["op": "create", "id": 22, "kind": "view"], ["op": "children", "id": 20, "ids": [21, 22]]]))
        XCTAssertEqual(p.navigationHost.syncCalls, navBefore, "a fill inside the found vertical scroller keeps the rows-only path")

        navBefore = p.navigationHost.syncCalls
        p.apply(wireBatch([["op": "children", "id": 5, "ids": [10, 30, 20]]]))
        XCTAssertEqual(p.navigationHost.syncCalls, navBefore + 1, "swapping vertical scrollers in the port runs nav sync")
        XCTAssertEqual(hatch(p), ObjectIdentifier(scroll30), "the route follows the scroller the search now finds")

        navBefore = p.navigationHost.syncCalls
        p.apply(wireBatch([["op": "create", "id": 40, "kind": "view"], ["op": "children", "id": 5, "ids": [10, 30, 20, 40]]]))
        XCTAssertEqual(p.navigationHost.syncCalls, navBefore, "a plain fill after the port's last scroller row keeps the rows-only path")
        XCTAssertEqual(hatch(p), ObjectIdentifier(scroll30))

        // A plain horizontal port the search reads before a wrapped vertical scroller.
        q.apply(wireBatch(vertical(60, x: 0) + [
            ["op": "create", "id": 50, "kind": "view"],
            ["op": "create", "id": 10, "kind": "view"],
        ] + route([5, 50]) + [
            ["op": "children", "id": 50, "ids": [60]],
            ["op": "children", "id": 5, "ids": [10]],
            ["op": "frame", "id": 50, "x": 0.0, "y": 400.0, "w": 390.0, "h": 400.0],
            ["op": "content", "id": 5, "w": 390.0, "h": 400.0],
        ]))
        let scroll60 = try XCTUnwrap(q.views[60]?.scrollView)
        waitFor("the route projects the wrapped vertical scroller") { hatch(q) == ObjectIdentifier(scroll60) }

        navBefore = q.navigationHost.syncCalls
        q.apply(wireBatch([["op": "create", "id": 11, "kind": "view"], ["op": "children", "id": 5, "ids": [10, 11]]]))
        XCTAssertEqual(q.navigationHost.syncCalls, navBefore, "a plain fill of a port holding no scroller keeps the rows-only path")
        XCTAssertEqual(hatch(q), ObjectIdentifier(scroll60))

        navBefore = q.navigationHost.syncCalls
        q.apply(wireBatch(vertical(70, x: 780) + [["op": "children", "id": 5, "ids": [10, 11, 70]]]))
        XCTAssertEqual(q.navigationHost.syncCalls, navBefore + 1, "making a vertical scroller in the port runs nav sync")
        XCTAssertEqual(hatch(q), ObjectIdentifier(try XCTUnwrap(q.views[70]?.scrollView)), "the route follows the new scroller")
    }

    /// On a menu-free page, hitting `RowWatch.walkLimit` while walking ancestors of an
    /// `aria-labelledby` carrier with an unresolved id must not trap the menu-node invariant
    /// or spuriously populate `menuNodes`.
    func testDeepAriaLabelledByOnMenuFreePageDoesNotCrashOrPopulateMenus() throws {
        let p = Presenter()
        defer { p.reset() }
        var ops: [[String: Any]] = [
            ["op": "collections", "items": [snapshot(5, revision: 1)]],
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 5, "kind": "list", "style": ["overflow_y": "scroll"]],
            ["op": "create", "id": 10, "kind": "view"],
            ["op": "create", "id": 20, "kind": "text", "props": ["id": "real-lbl", "text": "Title"]],
        ]
        // 520 nested views (> RowWatch.walkLimit = 512) ending in an `aria-labelledby="missing"` leaf.
        let base = 1000, depth = 520
        for i in 0..<depth {
            var props: [String: Any] = ["accessibilityLabel": "n\(i)"]
            if i == depth - 1 { props["accessibilityLabelledBy"] = "missing" }
            ops.append(["op": "create", "id": base + i, "kind": "view", "props": props])
        }
        for i in 0..<(depth - 1) { ops.append(["op": "children", "id": base + i, "ids": [base + i + 1]]) }
        ops += [
            ["op": "children", "id": 5, "ids": [10]],
            ["op": "children", "id": 1, "ids": [5, 20, base]],
            ["op": "roots", "ids": [1]],
        ]
        p.apply(wireBatch(ops))
        XCTAssertNotNil(p.views[UInt32(base + depth - 1)])

        p.listRowDependencies = nil
        XCTAssertTrue(p.onlyListRows(wireBatch([["op": "style", "id": 10, "style": ["opacity": 0.5]]])))
        var menus = try XCTUnwrap(p.listRowDependencies).menus(in: p)
        XCTAssertFalse(menus.hasMenus, "menu-free page must not populate menuNodes on walkLimit overflow")
        XCTAssertTrue(menus.allInvoked.isEmpty)
        XCTAssertTrue(menus.menuNodes.isEmpty)

        // Even when the deep carrier names an existing node, a menu-free page must not populate `menuNodes`.
        p.apply(wireBatch([["op": "props", "id": base + depth - 1, "set": ["accessibilityLabelledBy": "real-lbl"]]]))
        p.listRowDependencies = nil
        XCTAssertTrue(p.onlyListRows(wireBatch([["op": "style", "id": 10, "style": ["opacity": 0.6]]])))
        menus = try XCTUnwrap(p.listRowDependencies).menus(in: p)
        XCTAssertFalse(menus.hasMenus)
        XCTAssertTrue(menus.menuNodes.isEmpty)
    }

    func testRowLocalCanvasAndSurfaceOpsStayOnRowsOnlyPath() {
        let p = Presenter()
        p.apply(wireBatch([
            ["op": "collections", "items": [["view": 1, "revision": 1, "scrollSequence": 0, "count": 20, "totalExtent": 1000,
                                              "rows": [["view": 10, "root": 10, "epoch": 1]]]]],
            ["op": "create", "id": 1, "kind": "list", "style": ["overflow_y": "scroll"]],
            ["op": "create", "id": 10, "kind": "view"],
            ["op": "create", "id": 11, "kind": "canvas"],
            ["op": "create", "id": 12, "kind": "view"],
            ["op": "children", "id": 10, "ids": [11, 12]],
            ["op": "children", "id": 1, "ids": [10]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 320.0, "h": 400.0],
            ["op": "frame", "id": 10, "x": 0.0, "y": 0.0, "w": 320.0, "h": 48.0],
            ["op": "frame", "id": 11, "x": 0.0, "y": 0.0, "w": 32.0, "h": 32.0],
            ["op": "frame", "id": 12, "x": 40.0, "y": 0.0, "w": 120.0, "h": 32.0],
        ]))
        let rowOps: [[String: Any]] = [
            ["op": "canvas2d", "id": 11, "width": 32, "height": 32, "commands": []],
            ["op": "surface", "id": 12, "name": "card", "values": []],
            ["op": "surfaceWork", "id": 12],
            ["op": "table", "id": 12, "rows": 1, "cols": 1],
            ["op": "fragments", "id": 12, "columns": []],
        ]
        for op in rowOps {
            let classified = p.classifyListRows(wireBatch([op]))
            XCTAssertTrue(classified.rowsOnly, "\(op["op"] ?? "") inside a list row should keep nav on rows-only")
            XCTAssertTrue(classified.skipsMenus, "\(op["op"] ?? "") inside a list row should skip menu sync")
        }
        // Outside a list row, the same ops still fall back when not under a route's unread subtree.
        let rootCanvas = p.classifyListRows(wireBatch([["op": "canvas2d", "id": 1, "width": 32, "height": 32, "commands": []]]))
        XCTAssertFalse(rootCanvas.rowsOnly)
    }
}
#endif
