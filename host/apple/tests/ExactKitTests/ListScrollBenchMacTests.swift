#if os(macOS)
import AppKit
import XCTest
@testable import ExactKit
@testable import ExactImages
@testable import ExactCollections

/// Deterministic macOS virtualized list scroll benchmark and correctness check
/// modeled on expo/exact#3596: 36-point keyed inbox rows (short text, avatar
/// image, inert decorative subtree), 200-row window over 2,471 rows rebasing in
/// units of 100, scrolled 8,640 pt down and back up (360 x 24 pt steps each way).
final class ListScrollBenchMacTests: XCTestCase {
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
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("list-scroll-bench-\(UUID().uuidString)")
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

    /// 2,471 ordered Primary rows with a 200-row sliding window rebasing by 100
    /// rows (3,600 pt), or all 2,471 rows directly when `windowed` is false.
    static func inboxSource(total: Int = 2_471, windowed: Bool = true, appearanceNone: Bool = true, withDropZone: Bool = true) -> String {
        let listAppearance = appearanceNone ? #" appearance="none""# : ""
        let scrollProp = windowed ? " scroll=onScroll" : ""
        let dropZone = withDropZone ? "      row height=28 padding=\"0 12px\" drop=dropped testId=\"drop-target\"\n        text \"Inbox\" font-size=12" : ""
        let rowsDerive = windowed
            ? "  derive rows = allRows.slice(winStart, winStart + 200)"
            : "  derive rows = allRows"
        return """
        component InboxBench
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
        \(rowsDerive)
          action open(r: number)
            opened = r
          action dropped
            opened = opened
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
        \(dropZone)
              list\(listAppearance) virtualized=true estimated-item-height=36 flex=1 min-height=0 width="100%" overflow-x="hidden"\(scrollProp) testId="rows"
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

    private struct BenchFixture {
        let session: ExactSession
        let window: NSWindow
        let view: ExactView
        let list: NodeView
        var presenter: Presenter { session.presenter }
        var clip: NSClipView { list.scroll!.contentView }
        var document: NSView { list.scroll!.documentView! }
        var scrollView: ChainingScrollView { list.scroll! }

        func settle() {
            for _ in 0..<6 {
                presenter.settlePump()
                session.drainFill()
                RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.002))
            }
            window.layoutIfNeeded()
        }

        func mountedRowFramesInPort() -> [(key: String, globalIndex: Int, rect: NSRect)] {
            let port = clip.bounds
            guard let snap = presenter.listHost.entries[list.id]?.snapshot else { return [] }
            var out: [(String, Int, NSRect)] = []
            for row in snap.rows {
                guard let v = presenter.views[row.view] else { continue }
                let rect = v.convert(v.bounds, to: document)
                if rect.maxY > port.minY + 0.5 && rect.minY < port.maxY - 0.5 {
                    let key = v.props["listItemKey"] ?? ""
                    let idx = Int(key.drop { !$0.isNumber && $0 != "-" }) ?? -1
                    out.append((key, idx, rect))
                }
            }
            return out.sorted { $0.2.minY < $1.2.minY }
        }
    }

    private func makeFixture(windowed: Bool, appearanceNone: Bool, withDropZone: Bool = true, reuse: Bool = true) throws -> BenchFixture {
        _ = NSApplication.shared
        let s = ExactApp.shared.makeSession(label: "list-scroll-bench")
        s.runtime.useRowReuse(reuse)
        s.presenter.tables.painted = appearanceNone
        let view = ExactView(session: s)
        // 32px topbar + 28px drop zone + 756px viewport (21 x 36pt rows) = 816px
        let height: CGFloat = 756 + 32 + (withDropZone ? 28 : 0)
        let size = CGSize(width: 720, height: height)
        let win = NSWindow(contentRect: NSRect(origin: .zero, size: size), styleMask: [.titled, .resizable], backing: .buffered, defer: false)
        win.isReleasedWhenClosed = false
        let plan = try TableFixture.plan(Self.inboxSource(windowed: windowed, appearanceNone: appearanceNone, withDropZone: withDropZone))
        XCTAssertNil(s.boot(plan: plan, size: size).error)
        win.contentView = view
        view.layoutSubtreeIfNeeded()
        let list = try XCTUnwrap(s.presenter.views.values.first { $0.props["testId"] == "rows" })
        let f = BenchFixture(session: s, window: win, view: view, list: list)
        f.settle()
        session = s
        window = win
        return f
    }

    private static func cpuMs(_ clock: clockid_t) -> Double {
        Double(clock_gettime_nsec_np(clock)) / 1_000_000
    }

    private struct StepStats {
        var mainCpuMs: [Double] = []
        var wallMs: [Double] = []
        var stepMainCpu = [Double](repeating: 0, count: 5)
        var processCpuMs: Double = 0

        var totalMainCpu: Double { mainCpuMs.reduce(0, +) }
        var totalWall: Double { wallMs.reduce(0, +) }
        var maxMainCpu: Double { mainCpuMs.max() ?? 0 }
        var maxWall: Double { wallMs.max() ?? 0 }
        var over8: Int { mainCpuMs.filter { $0 > 8.33 }.count }
        var over16: Int { mainCpuMs.filter { $0 > 16.67 }.count }
        func p(_ q: Double) -> Double {
            let s = mainCpuMs.sorted()
            guard !s.isEmpty else { return 0 }
            return s[min(s.count - 1, Int(q * Double(s.count)))]
        }
    }

    private func runDirection(_ f: BenchFixture, steps: Int, deltaY: CGFloat, verifyEvery: Int = 60) -> StepStats {
        var stats = StepStats()
        let procStart = Self.cpuMs(CLOCK_PROCESS_CPUTIME_ID)
        #if DEBUG
        var virtualClock = CACurrentMediaTime()
        f.presenter.listClock = { virtualClock }
        #endif
        // Simulate live scroll active during wheel travel
        f.scrollView.liveScrolling = true
        defer { f.scrollView.liveScrolling = false }
        for step in 1...steps {
            #if DEBUG
            virtualClock += 1.0 / 120.0
            #endif
            let range = f.scrollView.scrollRange
            let nextY = min(range.maxY, max(range.minY, f.clip.bounds.minY + deltaY))
            let t0 = CACurrentMediaTime()
            let m0 = Self.cpuMs(CLOCK_THREAD_CPUTIME_ID)
            f.clip.scroll(to: NSPoint(x: 0, y: nextY))
            f.scrollView.reflectScrolledClipView(f.clip)
            let m1 = Self.cpuMs(CLOCK_THREAD_CPUTIME_ID)
            RunLoop.main.run(mode: .default, before: Date())
            let m2 = Self.cpuMs(CLOCK_THREAD_CPUTIME_ID)
            f.presenter.pump()
            let m3 = Self.cpuMs(CLOCK_THREAD_CPUTIME_ID)
            f.window.displayIfNeeded()
            let m4 = Self.cpuMs(CLOCK_THREAD_CPUTIME_ID)
            CATransaction.flush()
            let m5 = Self.cpuMs(CLOCK_THREAD_CPUTIME_ID)
            let wall = (CACurrentMediaTime() - t0) * 1000
            stats.mainCpuMs.append(m5 - m0)
            stats.wallMs.append(wall)
            stats.stepMainCpu[0] += m1 - m0
            stats.stepMainCpu[1] += m2 - m1
            stats.stepMainCpu[2] += m3 - m2
            stats.stepMainCpu[3] += m4 - m3
            stats.stepMainCpu[4] += m5 - m4
            if verifyEvery > 0 && step % verifyEvery == 0 {
                let visible = f.mountedRowFramesInPort()
                XCTAssertGreaterThanOrEqual(visible.count, 20, "step \(step): viewport covered by mounted rows")
                for i in 1..<visible.count {
                    XCTAssertEqual(visible[i].globalIndex, visible[i - 1].globalIndex + 1, "step \(step): contiguous keys")
                }
            }
        }
        stats.processCpuMs = Self.cpuMs(CLOCK_PROCESS_CPUTIME_ID) - procStart
        return stats
    }

    /// Correctness & occupancy test for the #3596 workload (always runs, fast).
    func testWindowedInboxScrollPreservesOccupancyIdentityAndOffset() throws {
        try installAvatarAssets()
        for appearanceNone in [true, false] {
            let f = try makeFixture(windowed: true, appearanceNone: appearanceNone)
            defer { f.session.destroy(); f.window.close(); session = nil; window = nil }
            let startRows = f.mountedRowFramesInPort()
            XCTAssertGreaterThanOrEqual(startRows.count, 20)
            XCTAssertEqual(startRows.first?.globalIndex, 0)
            XCTAssertEqual(f.clip.bounds.minY, 0, accuracy: 0.5)

            _ = runDirection(f, steps: 360, deltaY: 24, verifyEvery: 30)
            f.settle()
            let bottomRows = f.mountedRowFramesInPort()
            XCTAssertGreaterThanOrEqual(bottomRows.count, 20, "appearanceNone=\(appearanceNone): bottom covered")
            XCTAssertEqual(bottomRows.first?.globalIndex, 240, "appearanceNone=\(appearanceNone): 8,640pt / 36pt = row 240")

            _ = runDirection(f, steps: 360, deltaY: -24, verifyEvery: 30)
            f.settle()
            let endRows = f.mountedRowFramesInPort()
            XCTAssertGreaterThanOrEqual(endRows.count, 20, "appearanceNone=\(appearanceNone): restored covered")
            XCTAssertEqual(endRows.first?.globalIndex, 0, "appearanceNone=\(appearanceNone): starting row restored")
            XCTAssertEqual(f.clip.bounds.minY, 0, accuracy: 0.5, "appearanceNone=\(appearanceNone): starting offset restored")
        }
    }

    /// Opt-in benchmark (`EXACT_LIST_SCROLL_BENCH=1`) with detailed per-step timing and counts.
    func testInboxScrollBenchmark() throws {
        guard ProcessInfo.processInfo.environment["EXACT_LIST_SCROLL_BENCH"] != nil else {
            throw XCTSkip("Run with EXACT_LIST_SCROLL_BENCH=1")
        }
        try installAvatarAssets()
        let trials = max(1, Int(ProcessInfo.processInfo.environment["EXACT_LIST_SCROLL_TRIALS"] ?? "3") ?? 3)
        let modes: [(String, Bool, Bool)] = [
            ("windowed-painted", true, true),
            ("windowed-table", true, false),
            ("steady-painted", false, true),
            ("steady-table", false, false),
        ]
        let filter = ProcessInfo.processInfo.environment["EXACT_LIST_SCROLL_MODE"]
        for (name, windowed, appearanceNone) in modes where filter == nil || filter == name {
            var downTotals: [Double] = [], upTotals: [Double] = [], procTotals: [Double] = []
            var downMaxes: [Double] = [], upMaxes: [Double] = []
            var lastDown = StepStats(), lastUp = StepStats()
            var lastReports = 0
            for trial in 1...trials {
                let f = try makeFixture(windowed: windowed, appearanceNone: appearanceNone)
                #if DEBUG
                let reportsBefore = f.session.runtime.collectionFeedbackEntries
                #else
                let reportsBefore = 0
                #endif
                let down = runDirection(f, steps: 360, deltaY: 24, verifyEvery: 90)
                f.settle()
                let up = runDirection(f, steps: 360, deltaY: -24, verifyEvery: 90)
                f.settle()
                #if DEBUG
                lastReports = f.session.runtime.collectionFeedbackEntries - reportsBefore
                #else
                lastReports = 0
                #endif
                let endRows = f.mountedRowFramesInPort()
                XCTAssertEqual(endRows.first?.globalIndex, 0, "\(name) trial \(trial): restored k0")
                XCTAssertEqual(f.clip.bounds.minY, 0, accuracy: 0.5, "\(name) trial \(trial): restored y=0")
                downTotals.append(down.totalMainCpu)
                upTotals.append(up.totalMainCpu)
                procTotals.append(down.processCpuMs + up.processCpuMs)
                downMaxes.append(down.maxMainCpu)
                upMaxes.append(up.maxMainCpu)
                lastDown = down; lastUp = up
                f.session.destroy(); f.window.close(); session = nil; window = nil
            }
            func median(_ xs: [Double]) -> Double { let s = xs.sorted(); return s[s.count / 2] }
            let dSteps = lastDown.stepMainCpu.map { String(format: "%.1f", $0) }.joined(separator: "/")
            let uSteps = lastUp.stepMainCpu.map { String(format: "%.1f", $0) }.joined(separator: "/")
            let line = String(
                format: "BENCH %-16s trials=%d median_main_ms down=%.1f up=%.1f total=%.1f proc=%.1f | max_turn down=%.2f up=%.2f | p95=%.2f/%.2f | over8=%d/%d over16=%d/%d | reports=%d | steps(scroll/runloop/pump/disp/flush) down=[%@] up=[%@]",
                (name as NSString).utf8String!, trials,
                median(downTotals), median(upTotals), median(downTotals) + median(upTotals), median(procTotals),
                median(downMaxes), median(upMaxes),
                lastDown.p(0.95), lastUp.p(0.95),
                lastDown.over8, lastUp.over8, lastDown.over16, lastUp.over16,
                lastReports, dSteps, uSteps
            )
            FileHandle.standardError.write(Data((line + "\n").utf8))
        }
    }
}

/// Focused regression tests for the macOS list-scroll optimizations (#3596).
final class ListScrollOptMacTests: XCTestCase {
    func testCanvasAndPlacedAncestryTrackingClearsAfterDestroyAndDeinit() {
        _ = NSApplication.shared
        let hadOverlaysBefore = NodeView.hasCanvasOverlays
        let hadPlacedBefore = NodeView.hasPlacedViews
        autoreleasepool {
            let p = Presenter()
            p.apply(wireBatch([
                ["op": "create", "id": 1, "kind": "view"],
                ["op": "create", "id": 2, "kind": "canvas"],
                ["op": "create", "id": 3, "kind": "view"],
                ["op": "children", "id": 1, "ids": [2, 3]],
                ["op": "roots", "ids": [1]],
            ]))
            XCTAssertTrue(NodeView.hasCanvasOverlays, "live canvas registers its overlay")
            if let v3 = p.views[3] {
                v3.placementHidden = true
                XCTAssertTrue(NodeView.hasPlacedViews, "placed node registers itself")
            }
            p.apply(wireBatch([
                ["op": "destroy", "id": 2],
                ["op": "destroy", "id": 3],
                ["op": "children", "id": 1, "ids": []],
            ]))
            p.reset()
        }
        XCTAssertEqual(NodeView.hasCanvasOverlays, hadOverlaysBefore, "forgetting and deallocating canvas clears overlay tracking without weak-slot residue")
        XCTAssertEqual(NodeView.hasPlacedViews, hadPlacedBefore, "forgetting and deallocating placed view clears placement tracking")
    }

    func testListFillCostProbesTwoRowsAndIgnoresDemandLimitedTail() {
        var cost = Presenter.ListFillCost()
        // Fixed report overhead (~1.2 ms) on a 1-row cold probe in a 2.0 ms budget:
        // fitting == 1, yet lastSeconds (1.2 ms) < remaining * 0.9 (1.8 ms), so probe 2.
        cost.record(seconds: 0.0012, rows: 1, requested: 1)
        XCTAssertEqual(cost.rows(within: 0.002), 2, "probe 2 rows when a 1-row slice finished inside budget")

        // Amortized 2-row slice (1.4 ms -> 0.7 ms/row; EWMA ~1.075 ms/row) grows beyond 2.
        cost.record(seconds: 0.0014, rows: 2, requested: 2)
        XCTAssertGreaterThanOrEqual(cost.rows(within: 0.004), 3)

        // Establish a fast learned per-row rate (8 rows in 1.6 ms -> 0.2 ms/row).
        var fast = Presenter.ListFillCost()
        fast.record(seconds: 0.0002, rows: 1, requested: 1)
        fast.record(seconds: 0.0004, rows: 2, requested: 2)
        fast.record(seconds: 0.0008, rows: 4, requested: 4)
        fast.record(seconds: 0.0016, rows: 8, requested: 8)
        let beforeTail = fast.rows(within: 0.003)
        XCTAssertGreaterThanOrEqual(beforeTail, 8)
        // A demand-limited 1-row tail taking 1.0 ms (<= 0.2 ms * 8) must not collapse learned rate.
        fast.record(seconds: 0.0010, rows: 1, requested: 8)
        XCTAssertEqual(fast.rows(within: 0.003), beforeTail, "demand-limited tail slice preserves learned batch size")

        // A genuinely heavy 2-row slice exceeding budget drops back to 1.
        cost.record(seconds: 0.0030, rows: 2, requested: 2)
        XCTAssertEqual(cost.rows(within: 0.002), 1, "expensive 2-row slice drops back to 1")
    }

    func testRowReuseEpochIncrementsRowsAddedAndSizeMismatchFlag() throws {
        _ = NSApplication.shared
        let p = Presenter()
        let win = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 320, height: 240), styleMask: [.titled], backing: .buffered, defer: false)
        win.isReleasedWhenClosed = false
        win.contentView = p.viewport
        defer { p.reset(); win.close() }

        let listSnap1: [String: Any] = [
            "op": "collections",
            "items": [[
                "view": 1, "revision": 1, "scrollSequence": 0, "count": 20, "totalExtent": 720.0,
                "rows": [
                    ["view": 2, "root": 2, "index": 0, "epoch": 1, "measured": false, "size": 36.0],
                ],
                "correction": NSNull(),
            ]],
        ]
        p.apply(batchFixture(ops: [
            listSnap1,
            ["op": "create", "id": 1, "kind": "list"],
            ["op": "create", "id": 2, "kind": "view", "props": ["listItemKey": "k0"]],
            ["op": "style", "id": 1, "style": ["overflow_y": "scroll"]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 320.0, "h": 240.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 320.0, "h": 36.0],
        ], timers: false, motion: false, clock: nil, error: nil))
        let entry = try XCTUnwrap(p.listHost.entries[1])
        let addedAfterCreate = entry.rowsAdded
        XCTAssertEqual(addedAfterCreate, 0, "initial snapshot seeds entry with rowsAdded = 0")

        // RowReuse rebinds view 2 to index 1 with epoch 2; matching height (36.0) leaves rowsSizeMismatch false.
        let listSnapRebound: [String: Any] = [
            "op": "collections",
            "items": [[
                "view": 1, "revision": 2, "scrollSequence": 0, "count": 20, "totalExtent": 720.0,
                "rows": [
                    ["view": 2, "root": 2, "index": 1, "epoch": 2, "measured": false, "size": 36.0],
                ],
                "correction": NSNull(),
            ]],
        ]
        p.apply(batchFixture(ops: [
            ["op": "renew", "id": 2],
            listSnapRebound,
        ], timers: false, motion: false, clock: nil, error: nil))
        XCTAssertEqual(entry.rowsAdded, addedAfterCreate + 1, "RowReuse rebind (same view id, new epoch) counts toward rowsAdded")
        p.listHost.refreshMacRows(1)
        XCTAssertTrue(entry.rowsUnacknowledged)
        XCTAssertFalse(entry.rowsSizeMismatch, "matching unmeasured row height keeps rowsSizeMismatch false")

        // Changing row height to 52.0 must set rowsSizeMismatch true so measurements flush immediately.
        p.apply(wireBatch([
            ["op": "frame", "id": 2, "x": 0.0, "y": 36.0, "w": 320.0, "h": 52.0],
        ]))
        p.listHost.refreshMacRows(1)
        XCTAssertTrue(entry.rowsSizeMismatch, "mismatched row height marks rowsSizeMismatch true")

        // Moving travel adds half-viewport retirement hysteresis; rest returns to exact reach.
        XCTAssertEqual(CollectionFacts.retirementReach(moving: false), 3)
        XCTAssertEqual(CollectionFacts.retirementReach(moving: true), 3.5)
    }

    func testTextSelectionRangeShortCircuitsAndRenewPreservesShown() throws {
        _ = NSApplication.shared
        let p = Presenter()
        let win = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 320, height: 240), styleMask: [.titled], backing: .buffered, defer: false)
        win.isReleasedWhenClosed = false
        win.contentView = p.viewport
        defer { p.reset(); win.close() }

        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "text", "props": ["text": "Hello"]],
            ["op": "create", "id": 3, "kind": "view"],
            ["op": "children", "id": 1, "ids": [2, 3]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 320.0, "h": 100.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 100.0, "h": 20.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 30.0, "w": 100.0, "h": 20.0],
        ]))
        let textNode = try XCTUnwrap(p.views[2])
        XCTAssertFalse(p.selection.isActive)
        XCTAssertNil(p.selection.range(textNode), "inactive selection returns nil without walking")
        XCTAssertEqual(p.selection.shownParagraphs.map(\.id), [2])
        XCTAssertTrue(p.selection.mayMoveParagraph(1))
        XCTAssertFalse(p.selection.mayMoveParagraph(3), "non-paragraph container is excluded once shown cache is populated")

        // A renew + non-visibility style batch preserves the shown paragraph cache.
        p.apply(wireBatch([
            ["op": "renew", "id": 2],
            ["op": "style", "id": 2, "style": ["text_color": "#111111"]],
        ]))
        XCTAssertFalse(p.selection.mayMoveParagraph(3), "renew and color style batch keep shown cache intact")
        XCTAssertEqual(p.selection.shownParagraphs.map(\.id), [2])

        // A display: none batch invalidates the shown cache and hides the paragraph.
        p.apply(wireBatch([
            ["op": "style", "id": 2, "style": ["display": "none"]],
        ]))
        XCTAssertTrue(p.selection.shownParagraphs.isEmpty, "display: none invalidates shown paragraphs")
    }

    func testSyncDragDestinationsTracksIndexedPropsAndHandlers() throws {
        _ = NSApplication.shared
        let p = Presenter()
        let win = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 320, height: 240), styleMask: [.titled], backing: .buffered, defer: false)
        win.isReleasedWhenClosed = false
        win.contentView = p.viewport
        defer { p.reset(); win.close() }

        let clip = try XCTUnwrap(p.viewport.contentView as? DropClipView)
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "handlers": ["drop"],
             "props": ["dropAccept": "x-exact/landmark", "dataTransferType": "x-exact/card"]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 200.0, "h": 100.0],
        ]))
        let landmark = NSPasteboard.PasteboardType(try XCTUnwrap(DragAccept.appleCustomType("x-exact/landmark")))
        let card = NSPasteboard.PasteboardType(try XCTUnwrap(DragAccept.appleCustomType("x-exact/card")))
        XCTAssertTrue(clip.registeredTypes.contains(landmark), "indexed dropAccept custom type registers on DropClipView")
        XCTAssertTrue(clip.registeredTypes.contains(card), "indexed dataTransferType registers on DropClipView")

        // Destroying the drop listener cleans up custom types and drop node tracking.
        p.apply(wireBatch([
            ["op": "roots", "ids": []],
            ["op": "destroy", "id": 1],
        ]))
        XCTAssertTrue(clip.registeredTypes.isEmpty, "removing drop listeners clears DropClipView registered types")
        XCTAssertTrue(p.dragIndex.registeredNodes.isEmpty, "destroying drop listener removes it from dragIndex.registeredNodes")
    }

    func testSameWindowBackingNotificationPreservesTextSpecCache() throws {
        _ = NSApplication.shared
        let p = Presenter()
        let win = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 320, height: 240), styleMask: [.titled], backing: .buffered, defer: false)
        win.isReleasedWhenClosed = false
        win.contentView = p.viewport
        defer { p.reset(); win.close() }

        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "text", "props": ["text": "Row label"]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 320.0, "h": 40.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 200.0, "h": 20.0],
        ]))
        let textNode = try XCTUnwrap(p.views[2])
        _ = textNode.paragraphSpec()
        XCTAssertNotNil(textNode.cachedTextSpec)

        // Initial backing sync records window scale/colorSpace; repeated same-window notifications preserve cachedTextSpec.
        textNode.viewDidChangeBackingProperties()
        _ = textNode.paragraphSpec()
        XCTAssertNotNil(textNode.cachedTextSpec)
        textNode.viewDidChangeBackingProperties()
        XCTAssertNotNil(textNode.cachedTextSpec, "same-window backing notification keeps cached text spec intact")

        // Changing viewport magnification changes effective backing scale and invalidates the spec.
        p.viewport.maxMagnification = 2
        p.viewport.setMagnification(2, centeredAt: .zero)
        textNode.viewDidChangeBackingProperties()
        XCTAssertNil(textNode.cachedTextSpec, "magnification change invalidates cached text spec")
    }
}
#endif
