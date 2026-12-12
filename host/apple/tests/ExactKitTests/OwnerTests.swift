import CExact
import Foundation
import XCTest
#if os(macOS)
import AppKit
#endif
@testable import ExactKit
@testable import ExactCore

// @ref LLP 1072 T1/T5 — the owner thread's contract.
final class OwnerTests: XCTestCase {
    func testDocumentOwnerIsTheRuntimeThatResolvesStorage() {
        let session = ExactApp.shared.makeSession(label: "document-owner")
        defer { session.destroy() }
        XCTAssertEqual(session.documentOwner, UInt64(session.runtime.rt))
    }

    func testSyncRunsOnTheOwnerInOrder() {
        var seen: [Int] = []
        for i in 0..<100 {
            let onOwner = Owner.shared.sync { () -> Bool in seen.append(i); return Owner.shared.isOwner }
            XCTAssertTrue(onOwner)
        }
        XCTAssertEqual(seen, Array(0..<100))
        XCTAssertFalse(Owner.shared.isOwner)
    }

    func testTravelMailboxCoalescesUntilTheNextOwnerJob() {
        let runtime = Runtime()
        defer { runtime.destroy() }
        Owner.shared.sync {
            Owner.shared.callMain {
                let posts = Owner.shared.postedJobsForTests
                for n in 0..<120 {
                    Owner.shared.noteScroll(ScrollMailbox.Values(lease: runtime.completionLease,
                        runtime: runtime.rt, view: 1, position: .offset(page: false, left: 0, top: Double(n))))
                }
                XCTAssertEqual(Owner.shared.pendingScrollsForTests, 1)
                XCTAssertEqual(Owner.shared.postedJobsForTests, posts)
            }
            XCTAssertEqual(Owner.shared.pendingScrollsForTests, 1, "noting travel posts no owner job")
        }
        Owner.shared.sync { XCTAssertEqual(Owner.shared.pendingScrollsForTests, 0) }
    }

    /// A call the owner posts for main holds no job, and main has run it, on main, by the time a `sync` returns.
    func testAPostForMainHoldsNoJobAndRunsBeforeMainReadsAResult() {
        var ranOnMain = false
        let continued = DispatchSemaphore(value: 0)
        Owner.shared.post {
            Owner.shared.postMain { ranOnMain = Thread.isMainThread }
            continued.signal()
        }
        // Main serves nothing while it waits here: a post that waited for main would never signal
        XCTAssertEqual(continued.wait(timeout: .now() + 5), .success, "the owner went on without main")
        XCTAssertFalse(ranOnMain)
        Owner.shared.sync {}
        XCTAssertTrue(ranOnMain)
    }

    func testNestedSyncOnTheOwnerRunsInline() {
        let value = Owner.shared.sync { Owner.shared.sync { 7 } + 1 }
        XCTAssertEqual(value, 8)
    }

    func testCallMainFromTheOwnerIsServedWhileMainWaits() {
        let result = Owner.shared.sync { () -> (Bool, Int) in
            let answer = Owner.shared.callMain { () -> (Bool, Int) in (Thread.isMainThread, 41) }
            return (answer.0, answer.1 + 1)
        }
        XCTAssertTrue(result.0)
        XCTAssertEqual(result.1, 42)
    }

    func testARuntimeCallFromAServedCallbackIsRefusedNotDeadlocked() {
        let refused = Owner.shared.sync { () -> Int in
            Owner.shared.callMain { Owner.shared.sync({ 1 }, busy: -1) }
        }
        XCTAssertEqual(refused, -1)
    }

    private func preservesScheduling(_ refuse: (ExactSession) -> Batch) throws {
        #if os(macOS)
        _ = NSApplication.shared
        #endif
        let session = ExactApp.shared.makeSession(label: "busy-scheduling")
        defer { session.destroy() }
        session.clock = nil
        var active = Batch(ops: [], timers: true, motion: true, clock: nil, error: nil,
            timerDueMs: session.now() + 60_000)
        active.canvasOwed = true
        active.canvas = true
        active.frames = true
        active.spatial = true
        session.apply(active)
        let timer = try XCTUnwrap(session.clockTimer)
        XCTAssertTrue(session.changesNothing(active))
        let refused = refuse(session)
        XCTAssertNotNil(refused.error)
        session.applyUnlessEmpty(refused)
        XCTAssertTrue(session.changesNothing(active), "a busy refusal must preserve motion and the owed draw")
        XCTAssertEqual(session.timerDue, active.timerDueMs)
        XCTAssertTrue(session.clockTimer === timer)
        XCTAssertTrue(timer.isValid)
    }

    func testRegistryBusyBatchPreservesScheduling() throws {
        try preservesScheduling { _ in
            Batch.decode(Data(#"{"ops":[],"busy":true,"timers":false,"motion":false,"error":"runtime 1: busy: a call is already in progress on this runtime"}"#.utf8))
        }
    }

    func testRuntimeBusyDuringCallMainPreservesScheduling() throws {
        try preservesScheduling { session in
            Owner.shared.sync {
                Owner.shared.callMain {
                    session.runtime.on {
                        XCTFail("the owner is already waiting on main")
                        return Runtime.busy
                    }
                }
            }
        }
    }

    func testANotificationFromAServedCallbackRunsAfterTheCurrentJob() {
        var order: [String] = []
        Owner.shared.sync {
            Owner.shared.callMain {
                Owner.shared.syncOrLater { order.append("later") }
                order.append("served")
            }
            order.append("job")
        }
        // The deferred job runs after the one that asked; a later sync is
        // queued behind it.
        Owner.shared.sync { order.append("next") }
        XCTAssertEqual(order, ["served", "job", "later", "next"])
    }

    /// A native module's `call` that ends its session runs as a served
    /// callback: the runtime is freed after the owner's current job.
    func testADestroyFromAServedCallbackFreesTheRuntime() {
        let session = ExactApp.shared.makeSession(label: "destroy-in-callback")
        let rt = session.runtime.rt
        Owner.shared.sync { Owner.shared.callMain { session.destroy() } }
        XCTAssertTrue(session.runtime.destroyed)
        XCTAssertFalse(Owner.shared.sync { exact_in(rt, 1) != nil }, "the library still holds the runtime")
    }

    func testCallMainFromAnAsynchronousOwnerJobIsServedByTheMainQueue() {
        let done = expectation(description: "served")
        Owner.shared.sync {
            Owner.shared.callMain {
                Owner.shared.syncOrLater {
                    let onMain = Owner.shared.callMain { Thread.isMainThread }
                    XCTAssertTrue(onMain)
                    DispatchQueue.main.async { done.fulfill() }
                }
            }
        }
        wait(for: [done], timeout: 5)
    }

    func testOwnerBusyAndWhenIdleTrackQueuedAndFillJobs() {
        Owner.shared.sync {}
        XCTAssertFalse(Owner.shared.isBusy)
        XCTAssertFalse(Owner.shared.hasNonFillWork)

        let entered = DispatchSemaphore(value: 0)
        let release = DispatchSemaphore(value: 0)
        Owner.shared.post {
            entered.signal()
            _ = release.wait(timeout: .now() + 5)
        }
        XCTAssertEqual(entered.wait(timeout: .now() + 5), .success)
        XCTAssertTrue(Owner.shared.isBusy)
        XCTAssertTrue(Owner.shared.hasNonFillWork)

        var woke = false
        let idle = expectation(description: "owner idle after non-fill job")
        Owner.shared.whenIdle {
            XCTAssertTrue(Thread.isMainThread)
            woke = true
            idle.fulfill()
        }
        RunLoop.main.run(until: Date().addingTimeInterval(0.015))
        XCTAssertFalse(woke, "whenIdle waits until the running owner job finishes")
        release.signal()
        wait(for: [idle], timeout: 5)
        XCTAssertTrue(woke)
        XCTAssertFalse(Owner.shared.isBusy)
        XCTAssertFalse(Owner.shared.hasNonFillWork)

        // A fill-only job marks `isBusy` without marking `hasNonFillWork` until non-fill work joins.
        let fillEntered = DispatchSemaphore(value: 0)
        let fillRelease = DispatchSemaphore(value: 0)
        Owner.shared.post(isFill: true) {
            fillEntered.signal()
            _ = fillRelease.wait(timeout: .now() + 5)
        }
        XCTAssertEqual(fillEntered.wait(timeout: .now() + 5), .success)
        XCTAssertTrue(Owner.shared.isBusy)
        XCTAssertFalse(Owner.shared.hasNonFillWork)
        Owner.shared.post { _ = 1 }
        XCTAssertTrue(Owner.shared.hasNonFillWork, "non-fill work queued behind a fill marks hasNonFillWork")
        fillRelease.signal()
        Owner.shared.sync {}
        XCTAssertFalse(Owner.shared.isBusy)
        XCTAssertFalse(Owner.shared.hasNonFillWork)
    }

    #if os(macOS)
    func testViewResizeFromAServedCallbackReachesTheRootAfterTheCallback() throws {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }
        let source = dir.appendingPathComponent("app.contract"), plan = dir.appendingPathComponent("app.plan")
        try "component App\n  view\n    main testId=\"resize-root\" width=\"100%\" height=\"100%\"\n".write(to: source, atomically: true, encoding: .utf8)
        let compiler = Process()
        compiler.executableURL = URL(fileURLWithPath: try XCTUnwrap(ProcessInfo.processInfo.environment["EXACT_CONTRACT"]))
        compiler.arguments = ["build", source.path, "-o", plan.path]
        try compiler.run(); compiler.waitUntilExit()
        XCTAssertEqual(compiler.terminationStatus, 0)
        let session = ExactApp.shared.makeSession(label: "callback-resize")
        defer { session.destroy() }
        XCTAssertNil(session.boot(plan: try Data(contentsOf: plan), size: CGSize(width: 1024, height: 999)).error)
        let view = ExactView(session: session)
        view.setFrameSize(CGSize(width: 1024, height: 999))
        view.layout()
        let root = try XCTUnwrap(session.presenter.views.values.first { $0.props["testId"] == "resize-root" })
        XCTAssertEqual(root.frame.height, 999)
        Owner.shared.sync {
            Owner.shared.callMain {
                view.setFrameSize(CGSize(width: 1024, height: 1200))
                view.layout()
                view.setFrameSize(CGSize(width: 1024, height: 1366))
                view.layout()
            }
        }
        let restored = expectation(description: "latest resize applied after native callback")
        DispatchQueue.main.async {
            XCTAssertEqual(session.presenter.viewportSize.height, 1366)
            XCTAssertEqual(root.frame.height, 1366)
            // A later same-size pass must also keep the restored frame.
            view.layout()
            XCTAssertEqual(root.frame.height, 1366)
            Owner.shared.sync {
                Owner.shared.callMain {
                    view.setFrameSize(CGSize(width: 1024, height: 1400))
                    view.layout()
                }
            }
            session.destroy()
            let retiredBatches = session.appliedBatches
            DispatchQueue.main.async {
                XCTAssertEqual(session.appliedBatches, retiredBatches, "queued layout must not call a destroyed runtime")
                restored.fulfill()
            }
        }
        wait(for: [restored], timeout: 5)
    }
    #endif
}
