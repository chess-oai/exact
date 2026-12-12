#if os(iOS)
import UIKit
import XCTest
@testable import ExactControls
@testable import ExactCore
@testable import ExactKit

/// Differential and regression tests for #3189 iOS empty-batch fast paths:
/// `SegmentHost`, standalone `UITabBar`, `NodeView.settleZoom`, `ScrollPump`, and snapshot-only batches.
final class EmptyBatchFastPathIOSTests: XCTestCase {
    override func setUp() {
        super.setUp()
        ExactControls.install()
    }

    private func hostedPresenter(width: CGFloat = 390, height: CGFloat = 844) -> (Presenter, UIWindow) {
        let p = Presenter(), host = UIViewController()
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: width, height: height))
        window.rootViewController = host
        window.makeKeyAndVisible()
        host.view.addSubview(p.viewport)
        p.viewport.frame = window.bounds
        return (p, window)
    }

    private func tabOps(id: Int, textID: Int, title: String, selected: Bool, symbolID: Int? = nil, symbol: String? = nil) -> [[String: Any]] {
        var ops: [[String: Any]] = [
            ["op": "create", "id": id, "kind": "button", "handlers": ["press"],
             "props": ["accessibilityRole": "tab", "accessibilitySelected": selected ? "true" : "false"]],
        ]
        var children: [Int] = []
        if let symbolID, let symbol {
            ops.append(["op": "create", "id": symbolID, "kind": "image", "props": ["imageSource": "symbol:\(symbol)"]])
            children.append(symbolID)
        }
        ops.append(["op": "create", "id": textID, "kind": "text", "props": ["text": title]])
        children.append(textID)
        ops.append(["op": "children", "id": id, "ids": children])
        return ops
    }

    /// Item 1 (#3189): idle empty batches skip `SegmentHost.sync()`, while deferred tracking,
    /// ancestor trait/tint changes, `batch.segmentGroups`, and `batch.controlReads` still reconcile
    /// identically to a full `segments.sync()` oracle.
    func testEmptyBatchSkipsSegmentHostSyncUntilTrackingTraitTintOrGroupChanges() throws {
        let (actual, winA) = hostedPresenter()
        let (oracle, winO) = hostedPresenter()
        defer {
            actual.reset(); oracle.reset()
            winA.isHidden = true; winO.isHidden = true
        }

        let ops: [[String: Any]] = [
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "view", "props": ["accessibilityRole": "tablist"]],
        ] + tabOps(id: 3, textID: 4, title: "One", selected: true)
          + tabOps(id: 5, textID: 6, title: "Two", selected: false) + [
            ["op": "children", "id": 2, "ids": [3, 5]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 390.0, "h": 844.0],
            ["op": "frame", "id": 2, "x": 16.0, "y": 20.0, "w": 240.0, "h": 36.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 120.0, "h": 36.0],
            ["op": "frame", "id": 5, "x": 120.0, "y": 0.0, "w": 120.0, "h": 36.0],
        ]
        let groups: [[String: Any]] = [["id": 2, "kind": "segmented", "members": [3, 5]]]
        let segA = try XCTUnwrap(actual.segments as? SegmentHost)

        actual.apply(wireBatch(ops, segments: groups))
        oracle.apply(wireBatch(ops, segments: groups))
        oracle.segments.sync()

        func assertMatchesOracle(_ message: String, file: StaticString = #filePath, line: UInt = #line) throws {
            let ca = try XCTUnwrap(actual.segments.control(of: 2), file: file, line: line)
            let co = try XCTUnwrap(oracle.segments.control(of: 2), file: file, line: line)
            XCTAssertEqual(ca.numberOfSegments, co.numberOfSegments, message, file: file, line: line)
            XCTAssertEqual(ca.selectedSegmentIndex, co.selectedSegmentIndex, message, file: file, line: line)
            XCTAssertEqual(ca.isEnabled, co.isEnabled, message, file: file, line: line)
            for i in 0..<ca.numberOfSegments {
                XCTAssertEqual(ca.titleForSegment(at: i), co.titleForSegment(at: i), message, file: file, line: line)
            }
        }

        // Idle empty batch skips SegmentHost.sync().
        let settled = segA.syncCount
        actual.apply(wireBatch([]))
        oracle.apply(wireBatch([])); oracle.segments.sync()
        XCTAssertEqual(segA.syncCount, settled, "idle empty batch must skip SegmentHost.sync()")
        try assertMatchesOracle("idle empty batch matches oracle")

        // Deferred tracking update: changing selectedSegmentIndex without reporting sets `pending == true`,
        // keeping sync active until the choice settles, then returning to idle skipping.
        let controlA = try XCTUnwrap(actual.segments.control(of: 2))
        let controlO = try XCTUnwrap(oracle.segments.control(of: 2))
        controlA.selectedSegmentIndex = 1
        controlO.selectedSegmentIndex = 1
        let beforePending = segA.syncCount
        actual.apply(wireBatch([]))
        oracle.apply(wireBatch([])); oracle.segments.sync()
        XCTAssertEqual(segA.syncCount, beforePending + 1, "pending tracking update must not skip SegmentHost.sync()")
        XCTAssertEqual(controlA.selectedSegmentIndex, 1)
        // Return control selection to settled index (simulating tracking cancel), next empty batch settles and following skips.
        controlA.selectedSegmentIndex = 0
        controlO.selectedSegmentIndex = 0
        actual.apply(wireBatch([]))
        oracle.apply(wireBatch([])); oracle.segments.sync()
        let settledAfterTracking = segA.syncCount
        actual.apply(wireBatch([]))
        XCTAssertEqual(segA.syncCount, settledAfterTracking, "once tracking settles, idle empty batch skips again")

        // Ancestor tint & trait change must reconcile on the next empty batch and then settle.
        winA.tintColor = .systemPurple
        winO.tintColor = .systemPurple
        winA.traitOverrides.userInterfaceStyle = .dark
        winO.traitOverrides.userInterfaceStyle = .dark
        winA.layoutIfNeeded(); winO.layoutIfNeeded()
        let beforeTint = segA.syncCount
        actual.apply(wireBatch([]))
        oracle.apply(wireBatch([])); oracle.segments.sync()
        XCTAssertGreaterThan(segA.syncCount, beforeTint, "ancestor trait/tint change must trigger SegmentHost.sync()")
        try assertMatchesOracle("after ancestor trait/tint change")
        let afterTint = segA.syncCount
        actual.apply(wireBatch([]))
        XCTAssertEqual(segA.syncCount, afterTint, "subsequent idle empty batch skips after trait/tint sync")

        // batch.segmentGroups and batch.controlReads must reconcile.
        var groupBatch = wireBatch([])
        groupBatch.segmentGroups = [SegmentGroup(id: 2, kind: .segmented, members: [5, 3])]
        let beforeGroups = segA.syncCount
        actual.apply(groupBatch)
        oracle.apply(groupBatch); oracle.segments.sync()
        XCTAssertEqual(segA.syncCount, beforeGroups + 1)
        try assertMatchesOracle("after batch.segmentGroups reorder")

        var readBatch = wireBatch([])
        readBatch.controlReads = [3: ControlRead(face: Data(#"{"title":"One"}"#.utf8))]
        let beforeReads = segA.syncCount
        actual.apply(readBatch)
        oracle.apply(readBatch); oracle.segments.sync()
        XCTAssertEqual(segA.syncCount, beforeReads + 1)
        try assertMatchesOracle("after batch.controlReads")
    }

    /// Item 2 (#3189): standalone `UITabBar` dirty tracking is separated from `UISegmentedControl`,
    /// so idle empty batches and segmented-control-only edits skip re-walking standalone tab bars,
    /// while bar trait changes, title updates, `batch.rootTabs`, and `batch.segmentGroups` reconcile.
    func testStandaloneTabBarDirtyTrackingSeparatesFromSegmentedControls() throws {
        let (actual, winA) = hostedPresenter()
        let (oracle, winO) = hostedPresenter()
        defer {
            actual.reset(); oracle.reset()
            winA.isHidden = true; winO.isHidden = true
        }

        let ops: [[String: Any]] = [
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "view", "props": ["accessibilityRole": "tablist"]],
            ["op": "create", "id": 10, "kind": "view", "props": ["accessibilityRole": "tablist"]],
        ] + tabOps(id: 3, textID: 4, title: "SegA", selected: true)
          + tabOps(id: 5, textID: 6, title: "SegB", selected: false)
          + tabOps(id: 11, textID: 12, title: "Home", selected: true, symbolID: 13, symbol: "house")
          + tabOps(id: 14, textID: 15, title: "Settings", selected: false, symbolID: 16, symbol: "gear") + [
            ["op": "children", "id": 2, "ids": [3, 5]],
            ["op": "children", "id": 10, "ids": [11, 14]],
            ["op": "children", "id": 1, "ids": [2, 10]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 390.0, "h": 844.0],
            ["op": "frame", "id": 2, "x": 16.0, "y": 20.0, "w": 240.0, "h": 36.0],
            ["op": "frame", "id": 10, "x": 0.0, "y": 760.0, "w": 390.0, "h": 56.0],
        ]
        let groups: [[String: Any]] = [
            ["id": 2, "kind": "segmented", "members": [3, 5]],
            ["id": 10, "kind": "tabBar", "members": [11, 14]],
        ]
        let segA = try XCTUnwrap(actual.segments as? SegmentHost)

        actual.apply(wireBatch(ops, segments: groups))
        oracle.apply(wireBatch(ops, segments: groups))
        oracle.segments.sync()

        func assertBarMatchesOracle(_ message: String, file: StaticString = #filePath, line: UInt = #line) throws {
            let ba = try XCTUnwrap(actual.segments.bar(of: 10), file: file, line: line)
            let bo = try XCTUnwrap(oracle.segments.bar(of: 10), file: file, line: line)
            XCTAssertEqual(ba.items?.map(\.title), bo.items?.map(\.title), message, file: file, line: line)
            XCTAssertEqual(ba.selectedItem?.tag, bo.selectedItem?.tag, message, file: file, line: line)
        }

        // 1. Idle empty batch skips BOTH bar sync and segment sync.
        let barsIdle = segA.barSyncCount, segsIdle = segA.segmentSyncCount
        actual.apply(wireBatch([]))
        oracle.apply(wireBatch([])); oracle.segments.sync()
        XCTAssertEqual(segA.barSyncCount, barsIdle, "idle empty batch must skip standalone UITabBar sync")
        XCTAssertEqual(segA.segmentSyncCount, segsIdle, "idle empty batch must skip UISegmentedControl sync")
        try assertBarMatchesOracle("idle empty batch")

        // 2. Updating ONLY the segmented control's tab title does not re-walk the standalone UITabBar.
        let segUpdate: [[String: Any]] = [["op": "props", "id": 4, "set": ["text": "SegA2"]]]
        let barsBeforeSegEdit = segA.barSyncCount, segsBeforeSegEdit = segA.segmentSyncCount
        actual.apply(wireBatch(segUpdate))
        oracle.apply(wireBatch(segUpdate)); oracle.segments.sync()
        XCTAssertEqual(segA.segmentSyncCount, segsBeforeSegEdit + 1, "segmented edit must sync segments")
        XCTAssertEqual(segA.barSyncCount, barsBeforeSegEdit, "segmented edit must not re-walk standalone UITabBar")
        XCTAssertEqual(actual.segments.control(of: 2)?.titleForSegment(at: 0), "SegA2")

        // 3. Updating ONLY the standalone tab bar's title reconciles the bar without re-walking segments.
        let barUpdate: [[String: Any]] = [["op": "props", "id": 12, "set": ["text": "Inbox"]]]
        let barsBeforeBarEdit = segA.barSyncCount, segsBeforeBarEdit = segA.segmentSyncCount
        actual.apply(wireBatch(barUpdate))
        oracle.apply(wireBatch(barUpdate)); oracle.segments.sync()
        XCTAssertEqual(segA.barSyncCount, barsBeforeBarEdit + 1, "tab bar title update must sync standalone UITabBar")
        XCTAssertEqual(segA.segmentSyncCount, segsBeforeBarEdit, "tab bar title update must not re-walk UISegmentedControl")
        try assertBarMatchesOracle("after standalone tab title update")
        XCTAssertEqual(actual.segments.bar(of: 10)?.items?.first?.title, "Inbox")

        // 4. Trait change on the standalone tab bar triggers bar sync only on the next empty batch.
        let barA = try XCTUnwrap(actual.segments.bar(of: 10))
        let barO = try XCTUnwrap(oracle.segments.bar(of: 10))
        let barsBeforeTrait = segA.barSyncCount, segsBeforeTrait = segA.segmentSyncCount
        barA.traitOverrides.horizontalSizeClass = .regular
        barO.traitOverrides.horizontalSizeClass = .regular
        barA.updateTraitsIfNeeded(); barO.updateTraitsIfNeeded()
        actual.apply(wireBatch([]))
        oracle.apply(wireBatch([])); oracle.segments.sync()
        XCTAssertEqual(segA.barSyncCount, barsBeforeTrait + 1, "trait change on standalone UITabBar must reconcile")
        XCTAssertEqual(segA.segmentSyncCount, segsBeforeTrait, "standalone bar trait change must not re-walk UISegmentedControl")
        try assertBarMatchesOracle("after standalone bar trait change")

        // 5. `batch.rootTabs` reconciles standalone tab bars.
        var rootTabsBatch = wireBatch([])
        rootTabsBatch.rootTabs = []
        let barsBeforeRootTabs = segA.barSyncCount
        actual.apply(rootTabsBatch)
        oracle.apply(rootTabsBatch); oracle.segments.sync()
        XCTAssertEqual(segA.barSyncCount, barsBeforeRootTabs + 1, "batch.rootTabs must reconcile standalone UITabBar")
        try assertBarMatchesOracle("after batch.rootTabs")
    }

    /// Item 3 (#3189): empty batches skip `NodeView.settleZoom()` when settled, but run it after
    /// an inset resizes the scrollport between batches, a pending zoom arrives, or the zoom range changes.
    func testEmptyBatchSkipsSettleZoomUntilPendingZoomRangeOrInsetResize() throws {
        let (actual, winA) = hostedPresenter(width: 300, height: 300)
        let (oracle, winO) = hostedPresenter(width: 300, height: 300)
        defer {
            actual.reset(); oracle.reset()
            winA.isHidden = true; winO.isHidden = true
        }

        let ops: [[String: Any]] = [
            ["op": "create", "id": 1, "kind": "scroll",
             "style": ["overflow_x": "scroll", "overflow_y": "scroll", "min_zoom": 1, "max_zoom": 3]],
            ["op": "create", "id": 2, "kind": "view"],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 300.0, "h": 300.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 100.0, "h": 100.0],
            ["op": "content", "id": 1, "w": 100.0, "h": 100.0],
        ]
        actual.apply(wireBatch(ops))
        oracle.apply(wireBatch(ops))

        let nodeA = try XCTUnwrap(actual.views[1]), childA = try XCTUnwrap(actual.views[2]), svA = try XCTUnwrap(nodeA.scroll)
        let nodeO = try XCTUnwrap(oracle.views[1]), childO = try XCTUnwrap(oracle.views[2]), svO = try XCTUnwrap(nodeO.scroll)

        func assertZoomMatchesOracle(_ message: String, file: StaticString = #filePath, line: UInt = #line) {
            XCTAssertEqual(svA.zoomScale, svO.zoomScale, accuracy: 0.001, message, file: file, line: line)
            XCTAssertEqual(svA.minimumZoomScale, svO.minimumZoomScale, accuracy: 0.001, message, file: file, line: line)
            XCTAssertEqual(svA.maximumZoomScale, svO.maximumZoomScale, accuracy: 0.001, message, file: file, line: line)
            XCTAssertEqual(childA.zoomShift.x, childO.zoomShift.x, accuracy: 0.5, message, file: file, line: line)
            XCTAssertEqual(childA.zoomShift.y, childO.zoomShift.y, accuracy: 0.5, message, file: file, line: line)
            XCTAssertEqual(svA.contentSize.width, svO.contentSize.width, accuracy: 0.5, message, file: file, line: line)
            XCTAssertEqual(svA.contentSize.height, svO.contentSize.height, accuracy: 0.5, message, file: file, line: line)
        }

        // 1. Idle empty batch skips settleZoom().
        let settledCount = actual.zoomSettleCount
        actual.apply(wireBatch([]))
        oracle.apply(wireBatch([])); nodeO.settleZoom()
        XCTAssertEqual(actual.zoomSettleCount, settledCount, "idle empty batch must skip settleZoom()")
        assertZoomMatchesOracle("idle empty batch")
        XCTAssertEqual(childA.zoomShift, CGPoint(x: 100, y: 100), "100x100 child centered in 300x300 port")

        // 2. Resizing the scrollport by an inset between batches forces settleZoom() on the next empty batch.
        svA.contentInset = UIEdgeInsets(top: 40, left: 20, bottom: 40, right: 20)
        svO.contentInset = UIEdgeInsets(top: 40, left: 20, bottom: 40, right: 20)
        svA.layoutIfNeeded(); svO.layoutIfNeeded()
        let beforeInset = actual.zoomSettleCount
        actual.apply(wireBatch([]))
        oracle.apply(wireBatch([])); nodeO.settleZoom()
        XCTAssertEqual(actual.zoomSettleCount, beforeInset + 1, "scrollport inset resize must run settleZoom() on empty batch")
        assertZoomMatchesOracle("after inset resize")
        XCTAssertEqual(childA.zoomShift, CGPoint(x: 80, y: 60), "centered in 260x220 inset port")

        // 3. Subsequent idle empty batch skips again.
        let afterInset = actual.zoomSettleCount
        actual.apply(wireBatch([]))
        XCTAssertEqual(actual.zoomSettleCount, afterInset, "empty batch after inset settle skips again")

        // 4. Pending zoom write and zoom-range change both run settleZoom() cleanly.
        let zoomBatch: [[String: Any]] = [["op": "props", "id": 1, "set": ["scrollZoom": "2"]]]
        actual.apply(wireBatch(zoomBatch))
        oracle.apply(wireBatch(zoomBatch)); nodeO.settleZoom()
        assertZoomMatchesOracle("after scrollZoom=2")
        XCTAssertEqual(svA.zoomScale, 2, accuracy: 0.001)

        let clampBatch: [[String: Any]] = [["op": "style", "id": 1, "style": ["overflow_x": "scroll", "overflow_y": "scroll", "min_zoom": 1, "max_zoom": 1.5]]]
        actual.apply(wireBatch(clampBatch))
        oracle.apply(wireBatch(clampBatch)); nodeO.settleZoom()
        assertZoomMatchesOracle("after max_zoom clamp")
        XCTAssertEqual(svA.zoomScale, 1.5, accuracy: 0.001)
    }

    /// Item 4 (#3189): an empty batch that moved nothing and owes no text leaves `ScrollPump` idle
    /// on both `UIUpdateLink` and iOS 17 `FrameClock` (`usesAppClock = true`), even when far-offscreen
    /// paragraphs remain in `owedText`, while real text changes still schedule and settle.
    func testEmptyBatchLeavesScrollPumpIdleWithoutRequestingUpdates() throws {
        let (p, window) = hostedPresenter(width: 320, height: 480)
        defer { p.reset(); window.isHidden = true }

        let ops: [[String: Any]] = [
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "text", "props": ["text": "Visible line"]],
            ["op": "create", "id": 3, "kind": "text", "props": ["text": "Far offscreen line"]],
            ["op": "children", "id": 1, "ids": [2, 3]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 320.0, "h": 4000.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 20.0, "w": 300.0, "h": 24.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 3600.0, "w": 300.0, "h": 24.0],
        ]
        p.apply(wireBatch(ops))
        p.settlePump()
        XCTAssertFalse(p.scrollPump.asksForFrames, "settled pump must not ask for frames")
        XCTAssertFalse(p.scrollPump.requestsUpdates, "settled pump must not request UIUpdateLink updates")

        // Empty batch on UIUpdateLink path stays completely idle.
        p.apply(wireBatch([]))
        XCTAssertFalse(p.scrollPump.asksForFrames, "idle empty batch must not enable UIUpdateLink")
        XCTAssertFalse(p.scrollPump.requestsUpdates, "idle empty batch must not request continuous updates")

        // Empty batch on iOS 17 app-clock path (`usesAppClock = true`) also stays completely idle.
        p.scrollPump.usesAppClock = true
        p.apply(wireBatch([]))
        XCTAssertFalse(p.scrollPump.asksForFrames, "idle empty batch must not wake FrameClock on iOS 17 path")
        p.scrollPump.usesAppClock = false

        // A real text change still wakes the pump and updates pixels.
        p.apply(wireBatch([["op": "props", "id": 2, "set": ["text": "Updated line"]]]))
        XCTAssertTrue(p.scrollPump.asksForFrames, "text update must wake ScrollPump")
        p.settlePump()
        XCTAssertFalse(p.scrollPump.asksForFrames)
    }

    /// Item 5 (#3189): a collections-snapshot-only batch must reconcile a native menu button
    /// that was recreated outside menu sync, then return to taking the snapshot fast path.
    func testCollectionsSnapshotBatchReconcilesRecreatedNativeMenuButton() throws {
        if ExactEnv.agentPaints { throw XCTSkip("UIKit menus are disabled while agent paints") }
        let (p, window) = hostedPresenter()
        defer { p.reset(); window.isHidden = true }

        var face = ButtonFace()
        face.title = "Options"
        p.buttonFace = { _ in face }

        let ops: [[String: Any]] = [
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "control", "props": ["type": "button", "popovertarget": "menu"]],
            ["op": "create", "id": 10, "kind": "view", "props": ["id": "menu", "popover": "auto", "accessibilityRole": "menu"]],
            ["op": "create", "id": 11, "kind": "button", "props": ["popovertarget": "menu", "popovertargetaction": "hide"], "handlers": ["press"]],
            ["op": "create", "id": 12, "kind": "text", "props": ["text": "Edit"]],
            ["op": "children", "id": 11, "ids": [12]],
            ["op": "children", "id": 10, "ids": [11]],
            ["op": "children", "id": 1, "ids": [2, 10]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 390.0, "h": 844.0],
            ["op": "frame", "id": 2, "x": 16.0, "y": 20.0, "w": 120.0, "h": 44.0],
        ]
        p.apply(wireBatch(ops))

        let first = try XCTUnwrap(p.controls.controls[2] as? NativeButtonIOS)
        XCTAssertTrue(first.showsMenuAsPrimaryAction, "initial native menu button is wired to its menu")
        XCTAssertTrue(p.menus.nativeMenus[2] === first)
        XCTAssertFalse(p.nativeControlMenusOwed)

        // Recreate the native button outside a batch (as trait/projection sync does when rebuilding a control).
        first.removeFromSuperview()
        p.controls.controls.removeValue(forKey: 2)
        p.controls.sync(contents: false)
        let recreated = try XCTUnwrap(p.controls.controls[2] as? NativeButtonIOS)
        XCTAssertTrue(recreated !== first)
        XCTAssertFalse(recreated.showsMenuAsPrimaryAction, "recreated button waits for menu reconciliation")
        XCTAssertTrue(p.nativeControlMenusOwed)

        // A collections-snapshot-only batch must NOT bypass menu reconciliation while `nativeControlMenusOwed` is set.
        let snapshotBatch = wireBatch([["op": "collections", "collections": [:]]])
        p.apply(snapshotBatch)
        XCTAssertTrue(recreated.showsMenuAsPrimaryAction, "snapshot-only batch must reconcile recreated native menu button")
        XCTAssertNotNil(recreated.menu)
        XCTAssertTrue(p.menus.nativeMenus[2] === recreated)
        XCTAssertFalse(p.nativeControlMenusOwed)

        // Once reconciled, subsequent collections-snapshot-only batches stay on the fast path without syncing menus.
        let syncsAfterReconcile = p.menus.kept.syncCount
        p.apply(snapshotBatch)
        XCTAssertEqual(p.menus.kept.syncCount, syncsAfterReconcile, "settled snapshot-only batch stays on the fast path")
    }
}
#endif
