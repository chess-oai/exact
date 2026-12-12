#if os(iOS)
import UIKit
import XCTest
@testable import ExactCore
@testable import ExactKit
@testable import ExactFrameHealth

final class FrameHealthLiveIOSTests: XCTestCase {
    private static let plan: Result<Data, Error> = Result {
        let path = try XCTUnwrap(ProcessInfo.processInfo.environment["EXACT_FRAME_HEALTH_PLAN"])
        return try Data(contentsOf: URL(fileURLWithPath: path))
    }

    func testPlatformAgentTicksFrameTasksAndUsesTheAsyncOwner() throws {
        guard !ExactEnv.agentFreezes else { throw XCTSkip("this regression runs under platform timing and ordinary timing") }
        guard let scene = UIApplication.shared.connectedScenes.compactMap({ $0 as? UIWindowScene }).first else { throw missing("scene", "live frame tasks need a scene") }
        let session = ExactApp.shared.makeSession(label: "live-frame-tasks")
        let window = UIWindow(windowScene: scene), controller = UIViewController()
        let view = ExactView(session: session)
        controller.view = view; window.rootViewController = controller; window.frame = scene.screen.bounds; window.isHidden = false
        defer { window.isHidden = true; session.destroy() }
        session.clock = nil
        XCTAssertNil(session.boot(plan: try Self.plan.get(), size: window.bounds.size).error)
        let frame = expectation(description: "a real display frame advances every(frame)")
        var heard = false
        session.runtime.observeBatch = { [weak session] _, _ in
            guard let session, !heard,
                  let object = try? JSONSerialization.jsonObject(with: Data(session.runtime.agent("{\"op\":\"state\"}").utf8)) as? [String: Any],
                  ((object["slots"] as? [String: Any])?["ticks"] as? Int ?? 0) > 0 else { return }
            heard = true; frame.fulfill()
        }
        wait(for: [frame], timeout: 10)
        let state = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(session.runtime.agent("{\"op\":\"state\"}").utf8)) as? [String: Any])
        XCTAssertGreaterThan((state["slots"] as? [String: Any])?["ticks"] as? Int ?? 0, 0)
        XCTAssertTrue(ExactSession.asyncFills)
        session.frames.tasks = false; session.frames.timerSoon = false; session.frames.run(false)
        session.runtime.observeBatch = nil
        let entered = expectation(description: "the existing owner is deliberately held")
        let gate = DispatchSemaphore(value: 0), lock = NSLock()
        var ownerReleased = false
        Owner.shared.post {
            entered.fulfill()
            _ = gate.wait(timeout: .now() + 10)
            lock.lock(); ownerReleased = true; lock.unlock()
        }
        wait(for: [entered], timeout: 5)
        defer { gate.signal() }
        session.frames.submitMotionTick(now: session.now(), frame: nil)
        lock.lock(); let released = ownerReleased; lock.unlock()
        XCTAssertFalse(released, "the motion submission returns while its owner is held")
        XCTAssertTrue(session.tickInFlight)
        gate.signal()
        session.drainFill()
        session.runtime.observeBatch = nil
    }

    func testScrollObserverIsPassiveScopedAndDoesNotOwnTheFrameClock() throws {
        guard #available(iOS 18.0, *) else { throw XCTSkip("UIUpdateLink requires iOS 18") }
        let session = ExactApp.shared.makeSession(label: "passive-scroll")
        defer { session.destroy() }
        session.clock = nil
        let scroll = UIScrollView(frame: CGRect(x: 0, y: 0, width: 320, height: 480))
        guard let scene = UIApplication.shared.connectedScenes.compactMap({ $0 as? UIWindowScene }).first else { throw missing("scene", "passive observation requires a mounted view") }
        let window = UIWindow(windowScene: scene), controller = UIViewController()
        controller.view = scroll; window.rootViewController = controller; window.frame = scene.screen.bounds; window.isHidden = false
        defer { window.isHidden = true }
        let clock = FrameClock.shared.linksMade
        session.health.beginScroll(scroll, session: session)
        let observer = try XCTUnwrap(session.health.scrollObserver as? FrameHealthScrollObserver)
        let link = try XCTUnwrap(observer.link)
        XCTAssertFalse(link.requiresContinuousUpdates)
        XCTAssertFalse(link.wantsImmediatePresentation)
        XCTAssertFalse(link.wantsLowLatencyEventDispatch)
        XCTAssertEqual(link.preferredFrameRateRange, .default)
        XCTAssertEqual(FrameClock.shared.linksMade, clock)
        _ = session.health.setAgentCapture("start")
        session.health.agentCaptureUntil = CACurrentMediaTime() - 1
        observer.health.agentCaptureUntil = CACurrentMediaTime() - 1
        let observed = expectation(description: "native scroll updates reach the passive observer")
        var seen = false
        session.health.changed = {
            if !seen, observer.health.snapshot().callbacks > 0 { seen = true; observed.fulfill() }
        }
        defer { session.health.changed = nil }
        scroll.contentSize = CGSize(width: 320, height: 4000)
        scroll.setContentOffset(CGPoint(x: 0, y: 100), animated: true)
        wait(for: [observed], timeout: 10)
        XCTAssertEqual(observer.health.historyStatus().callbacks, 0, "expired detail capture keeps no native-scroll callbacks")
        XCTAssertEqual(session.health.captureID, 0)
        XCTAssertEqual(observer.health.captureID, 0)
        XCTAssertEqual(FrameClock.shared.linksMade, clock, "observation did not add display demand")
        scroll.removeFromSuperview()
        XCTAssertFalse(session.health.nativeScrollActive, "detachment closes observation without waiting for another update")
        XCTAssertNil(observer.link)
        XCTAssertEqual(observer.health.snapshot().running, 0)
    }

    func testLiveCaptureRecordsStreamedCommitsAndStaysInactiveWhenIdle() throws {
        guard let scene = UIApplication.shared.connectedScenes.compactMap({ $0 as? UIWindowScene }).first else {
            throw missing("scene", "live stream frame health requires a mounted scene")
        }
        let session = ExactApp.shared.makeSession(label: "ios-live-stream-commits")
        let window = UIWindow(windowScene: scene), controller = UIViewController()
        controller.view = session.presenter.viewport; window.rootViewController = controller; window.frame = scene.screen.bounds; window.isHidden = false
        defer { window.isHidden = true; session.destroy() }
        session.clock = nil
        session.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "text", "props": ["text": "tick 0"]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 320.0, "h": 240.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 120.0, "h": 24.0],
        ]))
        XCTAssertNil(session.frames.link)
        let health = session.health
        let started = health.setAgentCapture("start", duration: 10_000)
        XCTAssertEqual(started["capture"] as? Bool, true)
        let baseline = health.metrics(cursor: nil, extra: [:])
        let cursor = try XCTUnwrap(baseline["cursor"] as? [String: Any], "\(baseline)")

        // Truly idle live capture keeps the display link off and records zero frames.
        RunLoop.main.run(until: Date().addingTimeInterval(0.08))
        let idle = health.metrics(cursor: cursor, extra: [:])
        let idleFrames = try XCTUnwrap(idle["frames"] as? [String: Any], "\(idle)")
        XCTAssertEqual(idle["status"] as? String, "inactive")
        XCTAssertEqual(idleFrames["callbacks"] as? String, "0")
        XCTAssertEqual(idleFrames["intervals"] as? String, "0")
        XCTAssertEqual((idle["work"] as? [String: Any])?["records"] as? String, "0")
        XCTAssertNil(session.frames.link)

        // Streamed data commits outside the frame loop record callbacks, frame intervals and work.
        var step = 1
        let stream = Timer(timeInterval: 0.025, repeats: true) { timer in
            session.apply(wireBatch([["op": "props", "id": 2, "set": ["text": "tick \(step)"]]]))
            step += 1
            if step > 12 { timer.invalidate() }
        }
        RunLoop.main.add(stream, forMode: .common)
        defer { stream.invalidate() }
        let deadline = Date().addingTimeInterval(5)
        while Date() < deadline {
            let s = health.snapshot()
            if s.callbacks >= 3 && s.intervals >= 2 && s.worked >= 3 { break }
            RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.01))
        }
        stream.invalidate()
        let delta = health.metrics(cursor: cursor, extra: [:])
        let frames = try XCTUnwrap(delta["frames"] as? [String: Any])
        let work = try XCTUnwrap(delta["work"] as? [String: Any])
        XCTAssertGreaterThanOrEqual(Int(frames["callbacks"] as? String ?? "") ?? 0, 3)
        XCTAssertGreaterThanOrEqual(Int(frames["intervals"] as? String ?? "") ?? 0, 2)
        XCTAssertGreaterThanOrEqual(Int(work["records"] as? String ?? "") ?? 0, 3)
        XCTAssertEqual(frames["missedFrames"] as? String, "0")

        _ = health.setAgentCapture("stop")
        XCTAssertNil(session.frames.link)
        XCTAssertEqual(health.snapshot().running, 0)
    }
}
#endif
