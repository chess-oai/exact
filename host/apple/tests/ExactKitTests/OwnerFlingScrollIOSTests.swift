#if os(iOS)
import UIKit
import XCTest
import ExactCore
@testable import ExactKit
@testable import ExactCollections

/// Virtualized list scroll/rows work on iOS must not block the main thread in
/// `Owner.shared.sync` while unrelated work (e.g. a timer or reply commit) is
/// already running on `exact.owner` (#3868).
final class OwnerFlingScrollIOSTests: XCTestCase {
    private var sessions: [ExactSession] = []
    private var windows: [UIWindow] = []

    override func tearDown() {
        sessions.forEach { $0.destroy() }
        sessions = []
        windows.forEach { $0.isHidden = true }
        windows = []
        super.tearDown()
    }

    private func settleAnimated(_ session: ExactSession) {
        for _ in 0..<8 {
            session.presenter.scrollPump.settle()
            session.drainFill()
            if session.presenter.listHost.fillPending.isEmpty { return }
        }
        XCTFail("list still owes a fill after settlement")
    }

    private func bootList(plan: String, target: String, asyncFills: Bool) throws -> (ExactSession, NodeView, UIScrollView) {
        let previous = ExactSession.asyncFills
        ExactSession.asyncFills = asyncFills
        defer { ExactSession.asyncFills = previous }
        let session = ExactApp.shared.makeSession(label: "owner-fling-\(plan)-\(asyncFills)")
        sessions.append(session)
        let p = session.presenter
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 700))
        windows.append(window)
        window.addSubview(p.viewport)
        p.viewport.frame = window.bounds
        window.makeKeyAndVisible()
        XCTAssertNil(session.boot(plan: try fixturePlan(plan), size: window.bounds.size).error)
        session.apply(session.runtime.startOnFrame(false, at: session.now()))
        settleAnimated(session)
        waitForMainQueue("initial list continuations")
        let node = try XCTUnwrap(p.views.values.first { $0.props["testId"] == target })
        return (session, node, try XCTUnwrap(node.scrollView))
    }

    private func holdOwner(for delay: TimeInterval) -> (entered: DispatchSemaphore, done: DispatchSemaphore) {
        let entered = DispatchSemaphore(value: 0)
        let release = DispatchSemaphore(value: 0)
        let done = DispatchSemaphore(value: 0)
        Owner.shared.post {
            entered.signal()
            _ = release.wait(timeout: .now() + 5)
            done.signal()
        }
        XCTAssertEqual(entered.wait(timeout: .now() + 5), .success)
        DispatchQueue.global(qos: .userInteractive).asyncAfter(deadline: .now() + delay) {
            release.signal()
        }
        return (entered, done)
    }

    func testMovingScrollAndPumpTicksDoNotWaitOnABusyOwnerJob() throws {
        let wasRecording = HostPhases.shared.on
        HostPhases.shared.on = true
        defer { HostPhases.shared.on = wasRecording }

        // 1. Live iOS async path: 60 ms job on `exact.owner` while a virtualized
        //    list scrolls through covered travel, retirement, pump slices,
        //    `flushIfNeeded()`, and an uncovered hard fling.
        let (session, node, scroll) = try bootList(plan: "SHOP_SCROLL", target: "product-grid", asyncFills: true)
        let p = session.presenter
        var time = CACurrentMediaTime()
        p.scrollPump.clock = { time }
        node.scrollEnd = ScrollEnd(); node.scrollEnd?.live = true

        // Build an extended window first so travel crosses the retirement band too.
        p.listHost.motion = { _ in 4000 }
        scroll.contentOffset.y = 600
        p.listHost.fillSlice(node.id, limit: UInt32.max - 1)
        session.drainFill()
        waitForMainQueue("extended window lands")

        let holdMs = 0.06
        let entered = DispatchSemaphore(value: 0)
        let release = DispatchSemaphore(value: 0)
        Owner.shared.post {
            entered.signal()
            _ = release.wait(timeout: .now() + 5)
        }
        XCTAssertEqual(entered.wait(timeout: .now() + 5), .success)

        let syncBefore = HostPhases.shared.counted(.ownerSync)
        let windowStart = CACurrentMediaTime()
        var maxTickMs = 0.0
        var finalOffset: CGFloat = 600
        // Covered moving ticks + pump ticks + flushIfNeeded + uncovered jump, all while owner is held.
        let offsets: [CGFloat] = [660, 720, 780, 900, 1100, 1400, 1800, 2400, 3200]
        for offset in offsets {
            time += 1.0 / 120
            let t0 = CACurrentMediaTime()
            scroll.contentOffset.y = offset
            p.scrollPump.slice(until: .infinity)
            p.listHost.flushIfNeeded()
            let dtMs = (CACurrentMediaTime() - t0) * 1000
            maxTickMs = max(maxTickMs, dtMs)
            finalOffset = offset
        }
        let asyncWindowMs = (CACurrentMediaTime() - windowStart) * 1000
        let asyncSyncCalls = HostPhases.shared.counted(.ownerSync) - syncBefore

        XCTAssertEqual(asyncSyncCalls, 0, "no moving scroll/rows tick may block in Owner.sync while exact.owner is busy")
        XCTAssertLessThan(maxTickMs, 10, "each scroll/pump tick returns immediately instead of waiting on the owner")
        XCTAssertLessThan(asyncWindowMs, 30, "all 9 ticks complete well before the 60 ms owner job")
        XCTAssertTrue(p.listHost.waitingForOwner, "deferred work is armed to resume when exact.owner frees")
        XCTAssertTrue(session.hostOutstanding.contains("fill"))

        // Release the 60 ms owner barrier; main must coalesce to `finalOffset` with full coverage.
        DispatchQueue.global(qos: .userInteractive).asyncAfter(deadline: .now() + holdMs) {
            release.signal()
        }
        waitFor("owner job finishes and deferred collection work resumes") {
            !Owner.shared.isBusy && !p.listHost.waitingForOwner && p.listHost.covers(node.id)
        }
        session.drainFill()
        waitForMainQueue("final fill landing")

        XCTAssertFalse(p.listHost.waitingForOwner)
        XCTAssertTrue(p.listHost.covers(node.id), "visible viewport at final offset is covered with zero missed rows")
        let reportedOffset = try XCTUnwrap(p.listHost.entries[node.id]?.lastFacts?.offset)
        XCTAssertEqual(reportedOffset, Double(finalOffset), accuracy: 1.0,
                       "coalesced latest offset reaches the runner after the owner frees")

        // 2. Synchronous baseline (`EXACT_FILL_SYNC=1` / `asyncFills = false`):
        //    proves the exact same 60 ms owner job blocks synchronously when async
        //    fills are disabled (LLP 1072 T12) and captures before/after wait.
        let (syncSession, syncNode, syncScroll) = try bootList(plan: "SHOP_SCROLL", target: "product-grid", asyncFills: false)
        let sp = syncSession.presenter
        sp.scrollPump.clock = { time }
        syncNode.scrollEnd = ScrollEnd(); syncNode.scrollEnd?.live = true
        let (_, syncDone) = holdOwner(for: holdMs)
        let beforeSyncCount = HostPhases.shared.counted(.ownerSync)
        let syncT0 = CACurrentMediaTime()
        syncScroll.contentOffset.y = 3200
        let syncTickMs = (CACurrentMediaTime() - syncT0) * 1000
        let syncCalls = HostPhases.shared.counted(.ownerSync) - beforeSyncCount
        XCTAssertEqual(syncDone.wait(timeout: .now() + 5), .success)
        XCTAssertGreaterThanOrEqual(syncTickMs, 45, "synchronous mode waits for the 60 ms owner job")
        XCTAssertGreaterThanOrEqual(syncCalls, 1)
        XCTAssertTrue(sp.listHost.covers(syncNode.id))
        let summary = "M #3868 owner_hold_ms=60 before_sync_tick_ms=\(String(format: "%.2f", syncTickMs)) before_owner_syncs=\(syncCalls) after_max_tick_ms=\(String(format: "%.2f", maxTickMs)) after_total_9_ticks_ms=\(String(format: "%.2f", asyncWindowMs)) after_owner_syncs=\(asyncSyncCalls)"
        XCTContext.runActivity(named: summary) { _ in }
        print(summary)
    }

    func testCoveredRetirementInScrollPumpDefersWhileOwnerIsBusyThenRetires() throws {
        let wasRecording = HostPhases.shared.on
        HostPhases.shared.on = true
        defer { HostPhases.shared.on = wasRecording }

        let (session, node, scroll) = try bootList(plan: "SHOP_SCROLL", target: "product-grid", asyncFills: true)
        let p = session.presenter
        var time = CACurrentMediaTime()
        p.scrollPump.clock = { time }
        node.scrollEnd = ScrollEnd(); node.scrollEnd?.live = true

        // Build an extended window ahead so scrolling past `retire[0]` stays covered and sets `retireOwed`.
        p.listHost.motion = { _ in 6000 }
        scroll.contentOffset.y = 600
        p.listHost.fillSlice(node.id, limit: UInt32.max - 1)
        session.drainFill()
        waitForMainQueue("extended window lands")

        let entry = try XCTUnwrap(p.listHost.entries[node.id])
        let band = try XCTUnwrap(entry.snapshot.window)
        let port = try XCTUnwrap(p.listHost.geometry(node.id)).portMain
        let crossing = band.retire[0] + port + band.maxLead + 1
        XCTAssertLessThan(crossing + port, band.built[1], "the retire crossing stays covered")
        let rowsBefore = entry.snapshot.rows.count

        var retireReports = 0
        let origFeedback = p.listHost.onFeedback
        p.listHost.onFeedback = { bytes in
            if bytes.withUnsafeBytes({ $0.loadUnaligned(fromByteOffset: 92, as: UInt32.self) }) & 4 != 0 {
                retireReports += 1
            }
            origFeedback?(bytes)
        }

        let entered = DispatchSemaphore(value: 0)
        let release = DispatchSemaphore(value: 0)
        Owner.shared.post {
            entered.signal()
            _ = release.wait(timeout: .now() + 5)
        }
        XCTAssertEqual(entered.wait(timeout: .now() + 5), .success)

        let syncBefore = HostPhases.shared.counted(.ownerSync)
        p.listHost.motion = { _ in 0 }
        // Step smoothly to `crossing` so `owesRetirement` sets `retireOwed` while staying covered.
        var y = scroll.contentOffset.y
        while y < CGFloat(crossing) {
            time += 1.0 / 60
            y = min(CGFloat(crossing), y + 250)
            scroll.contentOffset.y = y
        }
        XCTAssertTrue(p.listHost.covers(node.id))
        XCTAssertTrue(p.listHost.hasRetireOwed, "covered crossing queued retireOwed")
        // Drive both `ScrollPump.slice` (two updates in case a spent one defers the first)
        // and a direct `fillSlice` while `exact.owner` is held for 60 ms.
        let t0 = CACurrentMediaTime()
        time += 1.0 / 60
        p.scrollPump.slice(until: .infinity)
        time += 1.0 / 60
        p.scrollPump.slice(until: .infinity)
        _ = p.listHost.fillSlice(node.id, limit: 8)
        let pumpMs = (CACurrentMediaTime() - t0) * 1000
        let syncCalls = HostPhases.shared.counted(.ownerSync) - syncBefore

        XCTAssertEqual(syncCalls, 0, "retireOwed in ScrollPump.pump must not block in Owner.sync while owner is busy")
        XCTAssertLessThan(pumpMs, 10)
        XCTAssertEqual(retireReports, 0)
        XCTAssertTrue(p.listHost.waitingForOwner)

        release.signal()
        waitFor("deferred retirement runs once owner frees") {
            !Owner.shared.isBusy && !p.listHost.waitingForOwner && retireReports >= 1
        }
        session.drainFill()
        XCTAssertGreaterThanOrEqual(retireReports, 1, "owed retirement runs after the owner job finishes")
        XCTAssertLessThan(entry.snapshot.rows.count, rowsBefore, "far rows were retired cleanly")
        XCTAssertTrue(p.listHost.covers(node.id))
        let note = "M #3868 retire_pump_ms=\(String(format: "%.2f", pumpMs)) owner_syncs=\(syncCalls) rows=\(rowsBefore)->\(entry.snapshot.rows.count)"
        XCTContext.runActivity(named: note) { _ in }
        print(note)
    }

    func testEdgeActionDefersWhileOwnerIsBusyThenFiresWithLatestOffset() throws {
        let wasRecording = HostPhases.shared.on
        HostPhases.shared.on = true
        defer { HostPhases.shared.on = wasRecording }

        let (session, node, scroll) = try bootList(plan: "QUIET_EDGE", target: "feed", asyncFills: true)
        let p = session.presenter
        node.scrollEnd = ScrollEnd(); node.scrollEnd?.live = true
        p.listHost.motion = { _ in nil }

        func reaches() throws -> String {
            try XCTUnwrap(p.views.values.first { $0.props["testId"] == "reaches" }).props["text"] ?? ""
        }
        XCTAssertEqual(try reaches(), "0")

        let entered = DispatchSemaphore(value: 0)
        let release = DispatchSemaphore(value: 0)
        Owner.shared.post {
            entered.signal()
            _ = release.wait(timeout: .now() + 5)
        }
        XCTAssertEqual(entered.wait(timeout: .now() + 5), .success)

        let syncBefore = HostPhases.shared.counted(.ownerSync)
        let t0 = CACurrentMediaTime()
        scroll.contentOffset.y = 201
        let dtMs = (CACurrentMediaTime() - t0) * 1000
        let syncCalls = HostPhases.shared.counted(.ownerSync) - syncBefore

        XCTAssertEqual(syncCalls, 0, "entering an edge while exact.owner is busy does not block main")
        XCTAssertLessThan(dtMs, 10)
        XCTAssertTrue(p.listHost.waitingForOwner)

        release.signal()
        waitFor("deferred edge report delivers after owner becomes idle") {
            !p.listHost.waitingForOwner && ((try? reaches()) == "1")
        }
        XCTAssertEqual(try reaches(), "1")
        XCTAssertTrue(p.listHost.covers(node.id))
    }

    func testAgentClockAndDrainFillStaySynchronousWhenOwnerIsBusy() throws {
        let (session, node, scroll) = try bootList(plan: "SHOP_SCROLL", target: "product-grid", asyncFills: true)
        let p = session.presenter

        // Under an agent virtual clock, collection work stays synchronous.
        session.clock = 0
        let (_, doneClock) = holdOwner(for: 0.04)
        let t0 = CACurrentMediaTime()
        scroll.contentOffset.y = 2400
        let clockDtMs = (CACurrentMediaTime() - t0) * 1000
        XCTAssertEqual(doneClock.wait(timeout: .now() + 5), .success)
        XCTAssertGreaterThanOrEqual(clockDtMs, 30, "virtual clock disables deferral for agent determinism")
        XCTAssertFalse(p.listHost.waitingForOwner)
        XCTAssertTrue(p.listHost.covers(node.id))

        // Back on the live clock, `drainFill()` waits and settles deferred work cleanly.
        session.clock = nil
        let (_, doneDrain) = holdOwner(for: 0.04)
        scroll.contentOffset.y = 4800
        XCTAssertTrue(p.listHost.waitingForOwner)
        session.drainFill()
        XCTAssertEqual(doneDrain.wait(timeout: .now() + 5), .success)
        XCTAssertFalse(p.listHost.waitingForOwner)
        XCTAssertTrue(p.listHost.covers(node.id))
    }

    func testPureOffMainFillStillDrainsAndRescuesUncoveredGapImmediately() throws {
        let (session, node, scroll) = try bootList(plan: "SHOP_SCROLL", target: "product-grid", asyncFills: true)
        let p = session.presenter
        let entered = DispatchSemaphore(value: 0)
        let release = DispatchSemaphore(value: 0)
        Owner.shared.post(isFill: true) {
            entered.signal()
            _ = release.wait(timeout: .now() + 5)
        }
        XCTAssertEqual(entered.wait(timeout: .now() + 5), .success)
        XCTAssertTrue(Owner.shared.isBusy)
        XCTAssertFalse(Owner.shared.hasNonFillWork)
        DispatchQueue.global(qos: .userInteractive).asyncAfter(deadline: .now() + 0.02) {
            release.signal()
        }
        scroll.contentOffset.y = 2800
        XCTAssertFalse(p.listHost.waitingForOwner, "a pure fill job preserves LLP 1072 T7 synchronous gap rescue")
        XCTAssertTrue(p.listHost.covers(node.id))
    }
}
#endif
