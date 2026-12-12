#if os(macOS)
import AppKit
import XCTest
@testable import ExactKit
@testable import ExactCore
@testable import ExactImages
@testable import ExactCollections

/// Covers the macOS keyed virtual list 100-row page shift workload from
/// expo/exact#3592: a 200-row sliding window over 2,471 ordered rows rebasing
/// by ±100 rows (±3,600 pt) on scroll, for both painted (`appearance="none"`)
/// and native `NSTableView` lists, plus direct retirement and whole-pixel grid
/// shift regressions.
final class PageShiftBenchMacTests: XCTestCase {
    private var assetRoot: URL?
    private var previousAssetRoot: URL?
    private var session: ExactSession?
    private var window: NSWindow?

    override func tearDown() {
        session?.destroy()
        session = nil
        window?.close()
        window = nil
        if let previousAssetRoot { ExactApp.shared.assetRoot = previousAssetRoot }
        previousAssetRoot = nil
        if let assetRoot { try? FileManager.default.removeItem(at: assetRoot) }
        assetRoot = nil
        super.tearDown()
    }

    private func installAvatarAssets() throws {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("page-shift-bench-\(UUID().uuidString)")
        let assets = dir.appendingPathComponent("assets")
        try FileManager.default.createDirectory(at: assets, withIntermediateDirectories: true)
        let colors: [(String, NSColor)] = [
            ("avatar-0.png", .systemBlue), ("avatar-1.png", .systemGreen),
            ("avatar-2.png", .systemOrange), ("avatar-3.png", .systemPurple),
        ]
        for (name, color) in colors {
            let rep = try XCTUnwrap(NSBitmapImageRep(
                bitmapDataPlanes: nil, pixelsWide: 24, pixelsHigh: 24, bitsPerSample: 8, samplesPerPixel: 4,
                hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0))
            NSGraphicsContext.saveGraphicsState()
            NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: rep)
            color.setFill()
            NSRect(x: 0, y: 0, width: 24, height: 24).fill()
            NSGraphicsContext.restoreGraphicsState()
            try XCTUnwrap(rep.representation(using: .png, properties: [:])).write(to: assets.appendingPathComponent(name))
        }
        previousAssetRoot = ExactApp.shared.assetRoot
        assetRoot = dir
        ExactApp.shared.assetRoot = dir
    }

    private static func inboxSource(total: Int = 2_471, appearanceNone: Bool = true) -> String {
        let listAppearance = appearanceNone ? #" appearance="none""# : ""
        return """
        component PageShiftBench
          state seed = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9]
          derive d1 = seed.concat(seed)
          derive d2 = d1.concat(d1)
          derive d3 = d2.concat(d2)
          derive d4 = d3.concat(d3)
          derive d5 = d4.concat(d4)
          derive d6 = d5.concat(d5)
          derive d7 = d6.concat(d6)
          derive d8 = d7.concat(d7)
          derive allRows = d8.map((x, i) => i).slice(0, \(total))
          state winStart = 0
          state rebases = 0
          state opened = 0 - 1
          derive rows = allRows.slice(winStart, winStart + 200)
          action open(r: number)
            opened = r
          action onScroll(scrollLeft: number, scrollTop: number)
            if scrollTop >= 4320 && winStart + 200 < \(total)
              winStart = winStart + 100
              rebases = rebases + 1
            else if scrollTop <= 720 && winStart >= 100
              winStart = winStart - 100
              rebases = rebases + 1
          view
            column width="100%" height="100%"
              row height=32 align-items="center" gap=8 padding="0 12px" box-sizing="border-box" testId="topbar"
                text `Primary ${winStart} rebases ${rebases} opened ${opened}` font-size=12 testId="status"
              list\(listAppearance) virtualized=true estimated-item-height=36 flex=1 min-height=0 width="100%" overflow-x="hidden" scroll=onScroll testId="rows"
                for r in rows key=`k${r}`
                  row press=open(r) testId=`row-${r}` height=36 align-items="center" gap=8 padding="0 12px" width="100%" box-sizing="border-box"
                    image (r % 4 == 0 ? "assets/avatar-0.png" : r % 4 == 1 ? "assets/avatar-1.png" : r % 4 == 2 ? "assets/avatar-2.png" : "assets/avatar-3.png") width=24 height=24 border-radius=12 flex-shrink=0 testId=`avatar-${r}`
                    column flex=1 min-width=0 gap=2
                      row align-items="center" gap=6 width="100%"
                        text `Sender ${r}` font-size=13 font-weight=600 white-space="nowrap" testId=`sender-${r}`
                        text `Thread subject line number ${r} for inbox` font-size=12 white-space="nowrap" flex=1 min-width=0 overflow="hidden" text-overflow="ellipsis" testId=`subject-${r}`
                      text `Short preview text for thread ${r}` font-size=11 white-space="nowrap" testId=`preview-${r}`
                    row align-items="center" gap=4 flex-shrink=0 aria-hidden="true" pointer-events="none"
                      box width=6 height=6 border-radius=3 background-color="#3b82f6"
                      box padding="1px 5px" border-radius=4 background-color="#e5e7eb"
                        box width=14 height=8 border-radius=2 background-color="#9ca3af"
                      box width=10 height=10 border-radius=2 border-width=1 border-style="solid" border-color="#d1d5db"
                    text `${(r % 12) + 1}:${r % 60 < 10 ? "0" : ""}${r % 60}` font-size=11 flex-shrink=0 testId=`time-${r}`

        """
    }

    private struct VisibleRow {
        let key: String
        let globalIndex: Int
        let offsetInPort: CGFloat
    }

    private struct BatchSummary {
        let totalOps: Int
        let hasShift: Bool
        let shiftDelta: Double
        let mountedRows: Int
        let pending: Bool
    }

    private static func summarize(_ batch: Batch) -> BatchSummary {
        var hasShift = false
        var shiftDelta = 0.0
        var mountedRows = 0
        var pending = false
        for op in batch.ops where op.op == .collections {
            if let first = op.collections?.first {
                mountedRows = first.rows.count
                pending = first.pending
                if let c = first.correction, let from = c.from {
                    hasShift = true
                    shiftDelta = c.offset - from
                }
            }
        }
        return BatchSummary(totalOps: batch.ops.count, hasShift: hasShift, shiftDelta: shiftDelta, mountedRows: mountedRows, pending: pending)
    }

    private func visibleRows(presenter: Presenter, list: NodeView) -> [VisibleRow] {
        guard let scroll = list.scroll, let doc = scroll.documentView,
              let snap = presenter.listHost.entries[list.id]?.snapshot else { return [] }
        let port = scroll.contentView.bounds
        var out: [VisibleRow] = []
        for row in snap.rows {
            guard let v = presenter.views[row.view] else { continue }
            let rect = v.convert(v.bounds, to: doc)
            if rect.maxY > port.minY + 0.5 && rect.minY < port.maxY - 0.5 {
                let key = v.props["listItemKey"] ?? ""
                let idx = Int(key.drop { !$0.isNumber && $0 != "-" }) ?? -1
                out.append(VisibleRow(key: key, globalIndex: idx, offsetInPort: rect.minY - port.minY))
            }
        }
        return out.sorted { $0.offsetInPort < $1.offsetInPort }
    }

    private func makeFixture(appearanceNone: Bool) throws -> (ExactSession, NSWindow, NodeView) {
        _ = NSApplication.shared
        let s = ExactApp.shared.makeSession(label: "page-shift-bench")
        s.runtime.useRowReuse(true)
        s.presenter.tables.painted = appearanceNone
        let view = ExactView(session: s)
        let size = CGSize(width: 720, height: 756 + 32)
        let win = NSWindow(contentRect: NSRect(origin: .zero, size: size), styleMask: [.titled, .resizable], backing: .buffered, defer: false)
        win.isReleasedWhenClosed = false
        let plan = try TableFixture.plan(Self.inboxSource(appearanceNone: appearanceNone))
        XCTAssertNil(s.boot(plan: plan, size: size).error)
        win.contentView = view
        view.layoutSubtreeIfNeeded()
        for _ in 0..<6 {
            s.presenter.settlePump()
            s.drainFill()
            RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.002))
        }
        win.layoutIfNeeded()
        let list = try XCTUnwrap(s.presenter.views.values.first { $0.props["testId"] == "rows" })
        session = s
        window = win
        return (s, win, list)
    }

    /// Drives the 100-row keyed sliding-window shift down and up on both a
    /// painted list and a native `NSTableView` list, verifying visual continuity,
    /// contiguous viewport coverage, zero `NSTableView` row reparenting across
    /// shifts, and clean teardown.
    func testKeyedPageShiftVisualContinuityAndInPlaceTableShift() throws {
        try installAvatarAssets()
        let wasOn = HostPhases.shared.on
        HostPhases.shared.on = true
        defer { HostPhases.shared.on = wasOn }

        for appearanceNone in [true, false] {
            let (s, win, list) = try makeFixture(appearanceNone: appearanceNone)
            defer { s.destroy(); win.close(); session = nil; window = nil }
            HostPhases.shared.on = true
            let presenter = s.presenter
            let scrollView = try XCTUnwrap(list.scroll)
            let clip = scrollView.contentView
            let feed = presenter.tables.feeds[list.id]
            if appearanceNone { XCTAssertNil(feed) } else { XCTAssertNotNil(feed) }

            var turnBatches: [BatchSummary] = []
            s.onApplyForTests = { batch in turnBatches.append(Self.summarize(batch)) }

            var virtualClock = CACurrentMediaTime()
            presenter.listClock = { virtualClock }

            func runDir(label: String, steps: Int, deltaY: CGFloat) {
                var shiftCount = 0
                scrollView.liveScrolling = true
                defer { scrollView.liveScrolling = false }

                for step in 1...steps {
                    virtualClock += 1.0 / 120.0
                    let range = scrollView.scrollRange
                    let nextY = min(range.maxY, max(range.minY, clip.bounds.minY + deltaY))
                    let beforeRows = visibleRows(presenter: presenter, list: list)
                    let homedBefore = feed?.homed ?? 0
                    let crossedBefore = feed?.crossed ?? 0
                    let movesBefore = feed?.moves ?? 0
                    turnBatches = []

                    let t0 = CACurrentMediaTime()
                    clip.scroll(to: NSPoint(x: 0, y: nextY))
                    scrollView.reflectScrolledClipView(clip)
                    RunLoop.main.run(mode: .default, before: Date())
                    win.displayIfNeeded()
                    CATransaction.flush()
                    let shiftTurnMs = (CACurrentMediaTime() - t0) * 1000

                    let hadShift = turnBatches.contains { $0.hasShift }
                    if hadShift {
                        shiftCount += 1
                        let afterRows = visibleRows(presenter: presenter, list: list)
                        XCTAssertGreaterThanOrEqual(afterRows.count, 20, "viewport covered after shift at step \(step)")
                        for i in 1..<afterRows.count {
                            XCTAssertEqual(afterRows[i].globalIndex, afterRows[i - 1].globalIndex + 1, "contiguous keys after shift")
                        }
                        if let b0 = beforeRows.first, let a0 = afterRows.first {
                            let expectedGlobal = b0.globalIndex * 36 - Int(b0.offsetInPort.rounded()) + Int(deltaY)
                            let actualGlobal = a0.globalIndex * 36 - Int(a0.offsetInPort.rounded())
                            XCTAssertEqual(actualGlobal, expectedGlobal, accuracy: 2, "visual continuity across shift at step \(step)")
                        }
                        // Surviving NSTableRowViews shift in place via beginUpdates/removeRows/insertRows
                        // instead of detaching rows to `home` or recreating cells.
                        if let feed {
                            XCTAssertEqual(feed.homed - homedBefore, 0, "no rows sent home across shift at \(label) step \(step)")
                            XCTAssertEqual(feed.crossed - crossedBefore, 0, "no rows crossed cells across shift at \(label) step \(step)")
                            XCTAssertEqual(feed.moves - movesBefore, 0, "no cell reparenting moves across shift at \(label) step \(step)")
                        }
                        // The rebase batch lands first in its turn (not behind a stale pre-shift fill slice).
                        XCTAssertTrue(turnBatches.first?.hasShift == true, "shift batch lands first in turn at \(label) step \(step)")
                        let winInfo = HostPhases.shared.window(from: t0, to: t0 + shiftTurnMs / 1000)
                        let phasesArr = (winInfo?["phases"] as? [[String: Any]]) ?? []
                        let phaseStr = phasesArr.compactMap { entry -> String? in
                            guard let name = entry["phase"] as? String, let ms = entry["ms"] as? Double, ms > 0.05 else { return nil }
                            return String(format: "%@=%.2f", name, ms)
                        }.joined(separator: " ")
                        let unattr = (winInfo?["unattributed"] as? Double) ?? 0
                        fputs(String(format: "SHIFT appearanceNone=%@ %@ step=%d turn=%.2fms batches=%d phases=[%@ unattr=%.2f]\n",
                                     appearanceNone ? "true" : "false", label, step, shiftTurnMs, turnBatches.count, phaseStr, unattr), stderr)
                    }
                    // Simulate the next display frame's pump after the turn completes.
                    presenter.pump()
                }
                XCTAssertGreaterThanOrEqual(shiftCount, 2, "expected at least two 100-row shifts in \(label)")
            }

            runDir(label: "DOWN", steps: 360, deltaY: 24)
            runDir(label: "UP", steps: 360, deltaY: -24)

            // Settling teardown leaves zero retired views hanging in the list container.
            presenter.finishTeardown()
            let doc = try XCTUnwrap(scrollView.documentView)
            for case let node as NodeView in doc.subviews {
                XCTAssertFalse(node.held, "no retired view left in document after finishTeardown")
            }
        }
    }

    /// Large non-staged plain destroy batches defer AppKit removals and cache
    /// teardown through `Teardown`, while any subtree containing a non-plain
    /// descendant (such as a native `input`) falls back cleanly to `destroyOne`.
    func testDirectRetireDefersPlainSubtreesAndFallsBackForNonPlainNodes() throws {
        _ = NSApplication.shared
        let p = Presenter()
        let win = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 400, height: 400), styleMask: [.titled], backing: .buffered, defer: false)
        win.isReleasedWhenClosed = false
        win.contentView = p.viewport
        defer { p.reset(); win.close() }

        // Build 18 plain 2-node rows (36 views >= DirectRetire.minimumDestroys) plus
        // 1 non-plain row holding a native `input` control (2 views).
        var bootOps: [[String: Any]] = [
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 400, "h": 400],
        ]
        var rowIDs: [Int] = []
        var nextID = 10
        var plainTops: [UInt32] = []
        var destroyOps: [[String: Any]] = []
        for i in 0..<18 {
            let row = nextID; let label = nextID + 1; nextID += 2
            rowIDs.append(row)
            plainTops.append(UInt32(row))
            bootOps.append(["op": "create", "id": row, "kind": "view"])
            bootOps.append(["op": "create", "id": label, "kind": "text", "props": ["text": "Row \(i)"]])
            bootOps.append(["op": "children", "id": row, "ids": [label]])
            bootOps.append(["op": "frame", "id": row, "x": 0, "y": i * 20, "w": 400, "h": 20])
            bootOps.append(["op": "frame", "id": label, "x": 0, "y": 0, "w": 400, "h": 20])
            destroyOps.append(["op": "destroy", "id": label])
            destroyOps.append(["op": "destroy", "id": row])
        }
        let nonPlainRow = nextID; let fieldNode = nextID + 1
        rowIDs.append(nonPlainRow)
        bootOps.append(["op": "create", "id": nonPlainRow, "kind": "view"])
        bootOps.append(["op": "create", "id": fieldNode, "kind": "input", "props": ["value": "draft"]])
        bootOps.append(["op": "children", "id": nonPlainRow, "ids": [fieldNode]])
        bootOps.append(["op": "frame", "id": nonPlainRow, "x": 0, "y": 360, "w": 400, "h": 20])
        bootOps.append(["op": "frame", "id": fieldNode, "x": 0, "y": 0, "w": 200, "h": 20])
        bootOps.append(["op": "children", "id": 1, "ids": rowIDs])
        destroyOps.append(["op": "destroy", "id": fieldNode])
        destroyOps.append(["op": "destroy", "id": nonPlainRow])
        p.apply(wireBatch(bootOps))

        let plainViews = try plainTops.map { try XCTUnwrap(p.views[$0]) }
        let nonPlainView = try XCTUnwrap(p.views[UInt32(nonPlainRow)])
        let fieldView = try XCTUnwrap(p.views[UInt32(fieldNode)])

        var retireOps: [[String: Any]] = [["op": "children", "id": 1, "ids": []]]
        retireOps.append(contentsOf: destroyOps)
        p.apply(wireBatch(retireOps))

        // Every destroyed node left `presenter.views` immediately.
        for id in plainTops { XCTAssertNil(p.views[id]) }
        XCTAssertNil(p.views[UInt32(nonPlainRow)])
        XCTAssertNil(p.views[UInt32(fieldNode)])

        // Plain tops were held offstage and deferred to Teardown (still in superview until teardown drains).
        for view in plainViews {
            XCTAssertTrue(view.held)
            XCTAssertNotNil(view.offstageAlpha)
            XCTAssertNotNil(view.superview, "plain top defers AppKit removal to Teardown")
        }
        // Non-plain subtree fell back to `destroyOne` and detached immediately without holding offstage.
        XCTAssertNil(nonPlainView.superview, "non-plain subtree detaches immediately")
        XCTAssertNil(nonPlainView.offstageAlpha, "non-plain subtree does not enter deferred offstage teardown")
        XCTAssertFalse(nonPlainView.held)
        XCTAssertGreaterThan(fieldView.loadGeneration, 0, "non-plain control forgot its resources immediately")

        // Draining Teardown removes all deferred plain tops cleanly.
        p.finishTeardown()
        for view in plainViews {
            XCTAssertNil(view.superview, "Teardown removed deferred plain top")
        }
    }

    /// A whole-pixel ±3,600-pt shift on a row advances every descendant's grid
    /// origin in place while preserving drawn frames and subpixel `gridDrop`.
    func testWholePixelPageShiftPreservesDescendantFramesAndGridOrigins() throws {
        let p = Presenter()
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "view"],
            ["op": "create", "id": 3, "kind": "view"],
            ["op": "create", "id": 4, "kind": "text", "props": ["text": "Subject"]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "children", "id": 2, "ids": [3]],
            ["op": "children", "id": 3, "ids": [4]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 720, "h": 7200],
            ["op": "frame", "id": 2, "x": 0, "y": 4320, "w": 720, "h": 36],
            ["op": "frame", "id": 3, "x": 44, "y": 4.25, "w": 600, "h": 28],
            ["op": "frame", "id": 4, "x": 0, "y": 1.25, "w": 600, "h": 14],
        ]))
        let child = try XCTUnwrap(p.views[3])
        let leaf = try XCTUnwrap(p.views[4])
        let beforeChildFrame = child.frame
        let beforeLeafFrame = leaf.frame
        let beforeLeafDrop = leaf.gridDrop

        // Shift row down by -3,600 pt (whole device pixels).
        p.apply(wireBatch([["op": "frame", "id": 2, "x": 0, "y": 720, "w": 720, "h": 36]]))
        XCTAssertEqual(child.frame, beforeChildFrame)
        XCTAssertEqual(leaf.frame, beforeLeafFrame)
        XCTAssertEqual(leaf.gridDrop, beforeLeafDrop, accuracy: 1e-6)
        XCTAssertEqual(child.grid?.origin.layoutY ?? 0, 724.25, accuracy: 1e-6)
        XCTAssertEqual(leaf.grid?.origin.layoutY ?? 0, 725.5, accuracy: 1e-6)
    }
}
#endif
