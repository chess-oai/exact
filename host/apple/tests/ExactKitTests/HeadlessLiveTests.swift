import XCTest
import ExactCore
import CExact
#if canImport(WidgetKit)
import ExactSnapshot
import Observation
import SwiftUI
#endif

private final class HeadlessReplyModule {
    let requested = XCTestExpectation(description: "the module holds the resource's reply")
    private let lock = NSLock()
    private var reply: UnsafeMutableRawPointer?

    func install(on session: HeadlessSession) {
        Owner.shared.sync {
            exact_set_app_module(session.core.runtime.rt, Self.later, nil, Unmanaged.passUnretained(self).toOpaque())
        }
        session.core.runtime.bindExtensions(["device"])
    }

    private static let later: ExactAppLaterFn = { ctx, body, length, reply, _ in
        guard let ctx, let body, let reply else { return }
        let module = Unmanaged<HeadlessReplyModule>.fromOpaque(ctx).takeUnretainedValue()
        let request = try? JSONSerialization.jsonObject(with: Data(bytes: body, count: length)) as? [String: Any]
        if request?["source"] as? String == "getBattery" {
            module.lock.withLock {
                XCTAssertNil(module.reply, "only one resource request is in flight")
                module.reply = reply
            }
            module.requested.fulfill()
        } else {
            Data("{}".utf8).withUnsafeBytes { bytes in
                exact_app_reply(reply, 200, bytes.bindMemory(to: UInt8.self).baseAddress, bytes.count)
            }
        }
    }

    /// Returning from the worker also orders its queued wake before a teardown on main.
    func complete() throws {
        let reply = try XCTUnwrap(lock.withLock {
            defer { self.reply = nil }
            return self.reply
        })
        let completed = DispatchSemaphore(value: 0)
        DispatchQueue.global(qos: .userInitiated).async {
            XCTAssertFalse(Thread.isMainThread)
            Data(#"{"level":0.42,"charging":false}"#.utf8).withUnsafeBytes { bytes in
                exact_app_reply(reply, 200, bytes.bindMemory(to: UInt8.self).baseAddress, bytes.count)
            }
            completed.signal()
        }
        XCTAssertEqual(completed.wait(timeout: .now() + 5), .success)
    }
}

/// A running app's headless session (LLP 1126.002 D3), as the watch drives it.
final class HeadlessLiveTests: XCTestCase {
    private func node(_ testId: String, in snapshot: HeadlessSession.Snapshot) throws -> HeadlessSession.Node {
        try XCTUnwrap(snapshot.nodes.values.first { $0.props["testId"] == testId }, testId)
    }
    private func text(_ testId: String, in snapshot: HeadlessSession.Snapshot) throws -> String {
        try node(testId, in: snapshot).lines.map(\.text).joined()
    }

    /// Back from the root's active route, as the watch's stack asks for it.
    private func back(_ session: HeadlessSession) throws -> HeadlessSession.Snapshot? {
        let root = try node("root", in: session.snapshot())
        return try session.back(root: root.id, route: XCTUnwrap(root.props["navigationKey"]), at: 0)
    }

    private func session(_ key: String, live: Bool) throws -> HeadlessSession {
        let clock = live ? HeadlessSession.liveNow() : 0
        return try HeadlessSession(plan: fixturePlan(key), size: CGSize(width: 200, height: 400),
                                   facts: SessionFacts(displayScale: 2, preferences: [], clock: clock), live: live)
    }

    private func withTempStore(_ body: () throws -> Void) throws {
        let receipt = try XCTUnwrap(try JSONSerialization.jsonObject(with: Runtime.bakedCompat()) as? [String: Any])
        let appID = try XCTUnwrap((receipt["inputs"] as? [String: Any])?["app"] as? String)
        let root = FileManager.default.temporaryDirectory.appendingPathComponent("exact-headless-live-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        let overrides = ["EXACT_APP_GROUP_ROOT": root.path, "EXACT_APP_GROUP_APP": appID, "EXACT_STORE": "real", "EXACT_WIDGET_WRITER": ""]
        let savedEnv = overrides.keys.map { ($0, getenv($0).map { String(cString: $0) }) }
        for (key, value) in overrides { setenv(key, value, 1) }
        defer {
            for (key, value) in savedEnv { if let value { setenv(key, value, 1) } else { unsetenv(key) } }
            try? FileManager.default.removeItem(at: root)
        }
        try body()
    }

    func testScrollingAnIntersectionTargetWakesAnIdleLiveSession() throws {
        let s = try session("INTERSECT", live: true)
        defer { s.onWake(nil); s.close() }
        _ = try s.pump(at: HeadlessSession.liveNow())
        waitForMainQueue("initial intersection delivery")
        let port = try node("port", in: s.snapshot())
        XCTAssertEqual(try text("facts", in: s.snapshot()), "1:false:0")
        XCTAssertNil(s.timerDue)
        var observed: [String] = []
        let entered = expectation(description: "scroll delivers the intersection without another owner job")
        s.onWake { [weak s] in
            do {
                let s = try XCTUnwrap(s)
                let snapshot = try s.pump(at: HeadlessSession.liveNow())
                observed.append(try self.text("facts", in: snapshot))
            } catch { XCTFail("\(error)") }
            entered.fulfill()
        }
        s.scrolled(port.id, left: 0, top: 150)
        wait(for: [entered], timeout: 5)
        XCTAssertEqual(observed, ["2:true:1"])
        let left = expectation(description: "reversal delivers the exit")
        s.onWake { [weak s] in
            do {
                let s = try XCTUnwrap(s)
                observed.append(try self.text("facts", in: s.pump(at: HeadlessSession.liveNow())))
            } catch { XCTFail("\(error)") }
            left.fulfill()
        }
        s.scrolled(port.id, left: 0, top: 0)
        wait(for: [left], timeout: 5)
        XCTAssertEqual(observed, ["2:true:1", "3:false:0"])
    }

    #if os(iOS) || os(tvOS)
    func testRemovingTheLastObserverCannotRestoreAnOlderQueuedOffset() throws {
        let s = try session("SCROLL_FACTS", live: false)
        defer { s.close() }
        let initial = try s.snapshot()
        let port = try node("port", in: initial).id
        let stop = try node("stop", in: initial).id
        let sample = try node("sample", in: initial).id
        let posts = Owner.shared.postedJobsForTests
        Owner.shared.sync {
            Owner.shared.callMain {
                s.scrolled(port, left: 0, top: 10)
            }
            // The owner is still in this job; the observed offset remains queued.
            _ = s.core.runtime.press(stop, now: 0)
            Owner.shared.callMain {
                s.core.runtime.scrolled(port, left: 0, top: 20, observing: false)
            }
        }
        Owner.shared.sync {}
        XCTAssertEqual(Owner.shared.postedJobsForTests - posts, 1,
                       "only the observed scroll wakes the owner")
        let sampled = try s.press(sample, at: 0)
        XCTAssertEqual(try text("sampled", in: sampled), "130",
                       "frame() reads the latest offset after the observer is removed")
    }
    #endif

    func testAResourceReplyWakesOnMainAndPumpsTheLiveSession() throws {
        let s = try session("HEADLESS_REPLY", live: true)
        let module = HeadlessReplyModule()
        defer { s.onWake(nil); s.close(); withExtendedLifetime(module) {} }
        module.install(on: s)
        try s.refresh(at: HeadlessSession.liveNow())
        wait(for: [module.requested], timeout: 5)
        waitForMainQueue("the activation's queued wakes")
        XCTAssertEqual(try text("battery", in: s.snapshot()), "1")
        XCTAssertNil(s.timerDue, "no timer can deliver this reply")
        let delivered = expectation(description: "the wake pumps the resource's reply")
        s.onWake { [weak s] in
            XCTAssertTrue(Thread.isMainThread)
            do {
                let s = try XCTUnwrap(s)
                XCTAssertEqual(try self.text("battery", in: s.pump(at: HeadlessSession.liveNow())), "0.42")
            } catch { XCTFail("\(error)") }
            delivered.fulfill()
        }
        try module.complete()
        wait(for: [delivered], timeout: 5)
        XCTAssertEqual(try text("battery", in: s.snapshot()), "0.42")
    }

    #if canImport(WidgetKit)
    @MainActor
    @available(iOS 17.0, macOS 14.0, visionOS 26.0, *)
    func testTheLiveModelPublishesRepliesWhileActiveAndInactive() throws {
        for phase in [ScenePhase.active, .inactive] {
            let s = try session("HEADLESS_REPLY", live: true)
            let module = HeadlessReplyModule()
            defer { s.close(); withExtendedLifetime(module) {} }
            module.install(on: s)
            let model = try LiveModel(session: s, phase: .active)
            model.firstFrame()
            wait(for: [module.requested], timeout: 5)
            waitForMainQueue("the activation's queued wakes")
            model.setPhase(phase)
            XCTAssertEqual(try text("battery", in: model.snapshot), "1")
            XCTAssertNil(s.timerDue)
            let published = expectation(description: "the \(phase) model publishes the reply on main")
            withObservationTracking { _ = model.snapshot } onChange: {
                XCTAssertTrue(Thread.isMainThread)
                published.fulfill()
            }
            try module.complete()
            wait(for: [published], timeout: 5)
            XCTAssertEqual(try text("battery", in: model.snapshot), "0.42")
            XCTAssertNil(model.failure)
        }
    }
    #endif

    func testQueuedWakesAndLateRepliesAfterCloseOrDeallocationAreHarmless() throws {
        XCTAssertTrue(Thread.isMainThread)
        for close in [true, false] {
            for queued in [true, false] {
                var s: HeadlessSession? = try session("HEADLESS_REPLY", live: true)
                let module = HeadlessReplyModule()
                defer { s?.close(); withExtendedLifetime(module) {} }
                module.install(on: try XCTUnwrap(s))
                try s?.refresh(at: HeadlessSession.liveNow())
                wait(for: [module.requested], timeout: 5)
                waitForMainQueue("the activation's queued wakes")
                var wakes = 0
                s?.onWake { wakes += 1 }
                if queued { try module.complete() }
                if close {
                    s?.close()
                    XCTAssertThrowsError(try s?.snapshot())
                } else {
                    weak let dropped = s
                    s = nil
                    XCTAssertNil(dropped, "the wake must not retain the session")
                }
                if !queued { try module.complete() }
                waitForMainQueue("the completed reply's queued wake")
                XCTAssertEqual(wakes, 0, "close=\(close), queued=\(queued)")
            }
        }
    }

    /// An `every(250, ...)` task keeps its deadline and keeps ticking across unchanged and
    /// changed store refreshes, catch-up advances, and action errors.
    func testHeadlessEvery250KeepsTickingAcrossStoreTurns() throws {
        try withTempStore {
            let s = try session("HEADLESS_LIVE", live: false)
            let peer = try session("HEADLESS_LIVE", live: false)
            defer { s.close(); peer.close() }
            try s.refresh(at: 0)
            try peer.refresh(at: 0)
            let fastID = try node("fast", in: s.snapshot()).id
            let failID = try node("fail", in: s.snapshot()).id
            let peerSaveID = try node("save", in: peer.snapshot()).id

            _ = try s.press(fastID, at: 0)
            XCTAssertEqual(s.timerDue, 250, "every(250, ...) arms its first deadline")

            // Reporter's exact sequence: an unchanged store refresh must keep the deadline.
            _ = try s.storeChanged()
            XCTAssertEqual(s.timerDue, 250, "an unchanged store refresh must keep the deadline")
            let tick1 = try s.advance(at: 250)
            XCTAssertEqual(try text("ticks", in: tick1), "1")
            XCTAssertEqual(s.timerDue, 500)

            // A changed store refresh updates persisted state and keeps the deadline.
            _ = try peer.press(peerSaveID, at: 0)
            let changed = try s.storeChanged()
            XCTAssertEqual(try text("saved", in: changed), "saved")
            XCTAssertEqual(s.timerDue, 500)

            // A second unchanged store refresh still keeps the deadline and advances to tick 2.
            _ = try s.storeChanged()
            XCTAssertEqual(s.timerDue, 500)
            let tick2 = try s.advance(at: 500)
            XCTAssertEqual(try text("ticks", in: tick2), "2")
            XCTAssertEqual(s.timerDue, 750)

            // Seeded random sequence over timer, store changed, store unchanged, resume and error turns.
            var clock = 500.0
            var savedValue = true
            var seen = [Int](repeating: 0, count: 5)
            for seed in [UInt64(1), 17, 73] {
                var rng = seed
                func nextKind() -> Int {
                    rng = rng &* 6364136223846793005 &+ 1442695040888963407
                    return Int((rng >> 33) % 5)
                }
                for step in 0..<40 {
                    let kind = nextKind()
                    seen[kind] += 1
                    switch kind {
                    case 0: // timer
                        let due = try XCTUnwrap(s.timerDue, "seed=\(seed) step=\(step)")
                        let before = try XCTUnwrap(Int(try text("ticks", in: s.snapshot())))
                        clock = max(clock, due)
                        let snap = try s.advance(at: clock)
                        XCTAssertGreaterThan(try XCTUnwrap(Int(try text("ticks", in: snap))), before, "seed=\(seed) step=\(step)")
                    case 1: // store changed
                        savedValue.toggle()
                        _ = try peer.press(peerSaveID, at: 0)
                        let snap = try s.storeChanged()
                        XCTAssertEqual(try text("saved", in: snap), savedValue ? "saved" : "plain", "seed=\(seed) step=\(step)")
                    case 2: // store unchanged
                        _ = try s.storeChanged()
                    case 3: // resume catch-up
                        clock += step % 2 == 0 ? 100 : 300
                        _ = try s.advance(at: clock)
                    case 4: // action error
                        XCTAssertThrowsError(try s.press(failID, at: clock), "seed=\(seed) step=\(step)")
                    default: break
                    }
                    let armed = try XCTUnwrap(s.timerDue, "seed=\(seed) step=\(step) kind=\(kind) lost deadline")
                    XCTAssertGreaterThan(armed, clock, "seed=\(seed) step=\(step) kind=\(kind) deadline stayed in the past")
                }
            }
            XCTAssertTrue(seen.allSatisfy { $0 > 0 }, "every turn kind ran: \(seen)")
        }
    }

    #if canImport(WidgetKit)
    @MainActor
    @available(iOS 17.0, macOS 14.0, visionOS 26.0, *)
    private func waitForTicks(_ target: Int, in model: LiveModel) throws {
        let reached = expectation(description: "live model ticks to \(target)")
        func observe() {
            if (try? Int(text("ticks", in: model.snapshot))) ?? -1 >= target {
                reached.fulfill()
                return
            }
            withObservationTracking { _ = model.snapshot } onChange: {
                DispatchQueue.main.async { MainActor.assumeIsolated { observe() } }
            }
        }
        observe()
        wait(for: [reached], timeout: 5)
    }

    /// `LiveModel` keeps its real `every(250, ...)` timer firing across an unchanged store
    /// refresh and a changed store refresh, with no test clock injected into the driver.
    @MainActor
    @available(iOS 17.0, macOS 14.0, visionOS 26.0, *)
    func testLiveModelKeepsEvery250TickingAcrossStoreTurns() throws {
        try withTempStore {
            let s = try session("HEADLESS_LIVE", live: true)
            let peer = try session("HEADLESS_LIVE", live: false)
            let model = try LiveModel(session: s, phase: .active)
            defer { model.setPhase(.background); s.close(); peer.close() }
            model.firstFrame()
            try peer.refresh(at: 0)
            let fastID = try node("fast", in: model.snapshot).id
            let peerSaveID = try node("save", in: peer.snapshot()).id

            model.press(fastID)
            let before = try XCTUnwrap(s.timerDue, "every(250, ...) arms a deadline")
            model.storeChanged()
            XCTAssertNil(model.failure)
            XCTAssertEqual(s.timerDue, before, "an unchanged store refresh must keep the deadline")
            try waitForTicks(1, in: model)
            XCTAssertNil(model.failure)

            _ = try peer.press(peerSaveID, at: 0)
            model.storeChanged()
            XCTAssertNil(model.failure)
            XCTAssertEqual(try text("saved", in: model.snapshot), "saved")
            let afterChanged = try XCTUnwrap(s.timerDue, "a changed store refresh keeps the deadline")
            model.storeChanged()
            XCTAssertEqual(s.timerDue, afterChanged, "a repeated unchanged store refresh keeps the deadline")
            let nextTarget = (try XCTUnwrap(Int(try text("ticks", in: model.snapshot)))) + 1
            try waitForTicks(nextTarget, in: model)
            XCTAssertNil(model.failure)
        }
    }
    #endif

    /// After twenty minutes wrist-down, the resume's one advance fires a 1 s
    /// ticker once, not once per missed beat.
    func testMissedBeatsFireOnceOnTheLiveClock() throws {
        let live = try session("HEADLESS_LIVE", live: true)
        defer { live.close() }
        let due = try XCTUnwrap(live.timerDue)
        XCTAssertEqual(try text("ticks", in: live.advance(at: due + 20 * 60_000)), "1")

        let seek = try session("HEADLESS_LIVE", live: false)
        defer { seek.close() }
        XCTAssertEqual(try text("ticks", in: seek.advance(at: 5_000)), "5", "the seek clock fires each beat")
    }

    /// The field wire the UIKit and AppKit fields sent before it moved to ExactCore,
    /// byte for byte (`runner/src/runner/field.rs` reads it), and the watch's replacement.
    func testTheFieldWireIsTheFieldsPayloads() {
        XCTAssertEqual(FieldWire.selection(start: 1, end: 3, direction: "forward", value: "a,b"), "1,3,forward,a,b")
        XCTAssertEqual(FieldWire.input(type: "insertText", data: "é", value: "xé", start: 2, end: 2),
                       "insertText,1,0,2,é2,2,none,xé")
        XCTAssertEqual(FieldWire.input(type: "deleteContentBackward", data: nil, cancelable: false, composing: true, value: "", start: 0, end: 0),
                       "deleteContentBackward,0,1,-1,0,0,none,")
        XCTAssertEqual(FieldWire.replacement("Palo 😀"), "insertReplacementText,0,0,9,Palo 😀7,7,none,Palo 😀")
    }

    /// A native control's title is read as the turn applies it, so a view's body
    /// reads a value, not the runtime.
    func testANativeControlCarriesItsTitle() throws {
        let s = try session("BUTTONS", live: false)
        defer { s.close() }
        let controls = try s.snapshot().nodes.values.filter { $0.kind == "control" }
        XCTAssertFalse(controls.isEmpty)
        XCTAssertTrue(controls.contains { !($0.controlTitle ?? "").isEmpty })
    }

    /// A native button's text is the control's, which no op carries: its title
    /// follows the text when the button's box stays the same.
    func testANativeControlsTitleFollowsItsText() throws {
        let s = try session("HEADLESS_LIVE", live: false)
        defer { s.close() }
        let flip = try node("flip", in: s.snapshot())
        XCTAssertEqual(flip.controlTitle, "Play")
        let pressed = try s.press(flip.id, at: 0)
        XCTAssertEqual(try node("flip", in: pressed).frame, flip.frame)
        XCTAssertEqual(try node("flip", in: pressed).controlTitle, "Stop")
    }

    /// A link to one of the app's routes goes there when no root hears `navigate`.
    func testALinkToARouteGoesThereWithNoNavigateHandler() throws {
        let s = try session("HEADLESS_BACK", live: false)
        defer { s.close() }
        let home = try XCTUnwrap(node("root", in: s.snapshot()).props["navigationKey"])
        XCTAssertNil(try s.follow("https://example.com/", at: 0), "not a route: the host's to open")
        let followed = try XCTUnwrap(s.follow("/detail", at: 0))
        XCTAssertNotEqual(try node("root", in: followed).props["navigationKey"], home)
        XCTAssertNoThrow(try node("detail-back", in: followed))
    }

    /// The keys of the stack, base first, after pressing each of `opens`.
    private func stack(_ s: HeadlessSession, _ opens: [String]) throws -> [String] {
        var keys = [try XCTUnwrap(node("root", in: s.snapshot()).props["navigationKey"])]
        for open in opens {
            try s.press(node(open, in: s.snapshot()).id, at: 0)
            keys.append(try XCTUnwrap(node("root", in: s.snapshot()).props["navigationKey"]))
        }
        return keys
    }

    /// A pop to the base stops at a route whose own Back keeps it there: the
    /// route beneath's Back is not pressed.
    func testAPopOfSeveralLevelsStopsWhereARouteStays() throws {
        let s = try session("HEADLESS_BACK", live: false)
        defer { s.close() }
        let keys = try stack(s, ["open", "open-more"])
        let root = try node("root", in: s.snapshot()).id
        let popped = try XCTUnwrap(s.back(root: root, routes: [keys[2], keys[1]], at: 0))
        XCTAssertEqual(try text("pressed", in: popped), "more")
        XCTAssertEqual(popped.nodes[root]?.props["navigationKey"], keys[2])
    }

    /// A pop to the base takes each level: the top by the router's own back, the
    /// next by its own control.
    func testAPopOfSeveralLevelsTakesEachLevel() throws {
        let s = try session("HEADLESS_BACK", live: false)
        defer { s.close() }
        let keys = try stack(s, ["open", "open-more-going"])
        let root = try node("root", in: s.snapshot()).id
        let popped = try XCTUnwrap(s.back(root: root, routes: [keys[2], keys[1]], at: 0))
        XCTAssertEqual(try text("pressed", in: popped), "detail")
        XCTAssertEqual(popped.nodes[root]?.props["navigationKey"], keys[0])
    }

    /// Two routes each hold an `id="back"`: Back from the pushed one presses its
    /// own, not the base route's, whose view id is lower.
    func testBackPressesTheActiveRoutesOwnControl() throws {
        let s = try session("HEADLESS_BACK", live: false)
        defer { s.close() }
        try s.press(node("open", in: s.snapshot()).id)
        XCTAssertEqual(try text("pressed", in: XCTUnwrap(back(s))), "detail")
    }

    /// A pushed route with no Back of its own declares none: Back pops it and
    /// never presses the base route's control.
    func testBackFromARouteWithoutItsOwnControlPops() throws {
        let s = try session("HEADLESS_BACK", live: false)
        defer { s.close() }
        let home = try XCTUnwrap(node("root", in: s.snapshot()).props["navigationKey"])
        try s.press(node("open-plain", in: s.snapshot()).id)
        XCTAssertNotEqual(try node("root", in: s.snapshot()).props["navigationKey"], home)
        let popped = try XCTUnwrap(back(s))
        XCTAssertEqual(try text("pressed", in: popped), "none")
        XCTAssertEqual(try node("root", in: popped).props["navigationKey"], home)
    }

    /// Re-entering `HeadlessSession` during `Owner.shared.callMain` refuses with `busy` instead of
    /// trapping via `Owner.unserved()`, and `takeCommands` / `HeadlessWakes.call` defer cleanly.
    func testHeadlessReentryDuringCallMainDoesNotTrapAndReportsBusy() throws {
        let s = try session("HEADLESS_LIVE", live: true)
        defer { s.onWake(nil); s.close() }
        let snap = try s.snapshot()
        let fastID = try node("fast", in: snap).id

        var turnError: ExactFailure?
        var snapError: ExactFailure?
        var commandsDuringBusy: [HeadlessSession.Command]?
        var inCallMain = false
        var wakeRanDuringCallMain = false
        let wakeDeferred = expectation(description: "wake handler installed during callMain runs once idle")

        Owner.shared.sync {
            Owner.shared.callMain {
                inCallMain = true
                defer { inCallMain = false }
                do {
                    _ = try s.press(fastID, at: HeadlessSession.liveNow())
                    XCTFail("press during Owner.callMain must refuse with busy")
                } catch let e as ExactFailure {
                    turnError = e
                } catch {
                    XCTFail("unexpected error: \(error)")
                }
                do {
                    _ = try s.snapshot()
                    XCTFail("snapshot during Owner.callMain must refuse with busy")
                } catch let e as ExactFailure {
                    snapError = e
                } catch {
                    XCTFail("unexpected error: \(error)")
                }
                commandsDuringBusy = s.takeCommands()
                s.onWake {
                    wakeRanDuringCallMain = inCallMain
                    wakeDeferred.fulfill()
                }
                // Trigger a wake while owner is still serving main — must defer instead of trapping.
                s.scrolled(fastID, left: 0, top: 0)
            }
        }
        XCTAssertEqual(turnError?.busy, true, "turn busy refusal must set ExactFailure.busy")
        XCTAssertEqual(snapError?.busy, true, "snapshot busy refusal must set ExactFailure.busy")
        XCTAssertEqual(commandsDuringBusy?.isEmpty, true, "takeCommands during busy returns empty instead of trapping")
        // Verify onWake still works once owner is idle.
        let replySession = try session("HEADLESS_REPLY", live: true)
        let module = HeadlessReplyModule()
        defer { replySession.onWake(nil); replySession.close(); withExtendedLifetime(module) {} }
        module.install(on: replySession)
        try replySession.refresh(at: HeadlessSession.liveNow())
        wait(for: [module.requested], timeout: 5)
        waitForMainQueue("initial wakes")
        replySession.onWake { wakeDeferred.fulfill() }
        try module.complete()
        wait(for: [wakeDeferred], timeout: 5)
        XCTAssertFalse(wakeRanDuringCallMain)
    }

    #if canImport(WidgetKit)
    /// A C-ABI / owner busy refusal in `LiveModel` leaves armed timers, `failure`, `inactiveNotBefore`,
    /// and unconsumed `firstFrame()` / `storeChanged()` notifications intact, then drains once idle.
    @MainActor
    @available(iOS 17.0, macOS 14.0, visionOS 26.0, *)
    func testLiveModelBusyRefusalPreservesTimerFailureDeadlineAndPendingNotifications() throws {
        let s = try session("HEADLESS_LIVE", live: true)
        let model = try LiveModel(session: s, phase: .active)
        defer { model.setPhase(.background); s.close() }

        let fastID = try node("fast", in: model.snapshot).id
        model.press(fastID)
        XCTAssertTrue(model.hasArmedTimer, "every(250, ...) arms a timer")
        model.setPhase(.inactive)
        let timerBefore = model.armedTimerFireDate
        let deadlineBefore = model.inactiveDeadline

        Owner.shared.sync {
            Owner.shared.callMain {
                model.firstFrame()
                model.storeChanged()
                model.fireTimer()
                model.press(fastID)

                XCTAssertNil(model.failure, "busy refusal must not set failure or 1 s failure backoff")
                XCTAssertTrue(model.hasArmedTimer, "busy refusal must keep the armed timer intact")
                XCTAssertEqual(model.armedTimerFireDate, timerBefore, "busy refusal must not replace armed timer with 1 s backoff")
                XCTAssertEqual(model.inactiveDeadline, deadlineBefore, "refused inactive fireTimer must not advance inactiveNotBefore by 60 s")
                XCTAssertFalse(model.hasShownFirstFrame, "refused firstFrame() must stay unconsumed until owner is idle")
                XCTAssertTrue(model.hasPendingNotifications, "refused notifications stay queued for retry")
            }
        }

        waitFor("deferred LiveModel notifications drain once owner is idle") {
            MainActor.assumeIsolated { model.hasShownFirstFrame && !model.hasPendingNotifications }
        }
        XCTAssertNil(model.failure)
    }
    #endif
}
