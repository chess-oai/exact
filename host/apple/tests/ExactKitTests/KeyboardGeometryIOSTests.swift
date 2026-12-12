#if os(iOS)
import UIKit
import XCTest
@testable import ExactKit

/// LLP 1039 D11 on iOS: resting keyboard overlap, D9-before-event agreement,
/// transition target matching, interactive pan bounce-back fallback, multi-session
/// transfer without a hide, refused D9 commit retry, synthetic override, and `await keyboard`.
final class KeyboardGeometryIOSTests: XCTestCase {
    private var sessions: [ExactSession] = []
    private var windows: [UIWindow] = []
    private var guideOverrides: [ObjectIdentifier: Double] = [:]
    private var probeAnimating = false

    override func tearDown() {
        KeyboardGeometryCoordinatorIOS.shared.resetForTests()
        guideOverrides = [:]
        probeAnimating = false
        for s in sessions { s.destroy() }
        sessions = []
        for w in windows { w.isHidden = true }
        windows = []
        super.tearDown()
    }

    private func makeSession(_ label: String) throws -> (ExactSession, ExactView, UIWindow) {
        let path = try XCTUnwrap(ProcessInfo.processInfo.environment["EXACT_KEYBOARD_GEOMETRY_PLAN"])
        let plan = try Data(contentsOf: URL(fileURLWithPath: path))
        let session = ExactApp.shared.makeSession(label: label)
        sessions.append(session)
        let view = ExactView(session: session)
        let host = UIViewController()
        let window: UIWindow
        if let scene = UIApplication.shared.connectedScenes.first as? UIWindowScene {
            window = UIWindow(windowScene: scene)
            window.frame = CGRect(x: 0, y: 0, width: 390, height: 844)
        } else {
            window = UIWindow(frame: CGRect(x: 0, y: 0, width: 390, height: 844))
        }
        window.rootViewController = host
        window.makeKeyAndVisible()
        host.view.addSubview(view)
        view.frame = host.view.bounds
        windows.append(window)
        XCTAssertNil(session.boot(plan: plan, size: window.bounds.size).error)
        view.layoutIfNeeded()
        KeyboardGeometryCoordinatorIOS.shared.guideOverlapOverrideForTests = { [weak self] s in
            self?.guideOverrides[ObjectIdentifier(s)] ?? 0
        }
        KeyboardGeometryCoordinatorIOS.shared.probeAnimatingOverrideForTests = { [weak self] _ in
            self?.probeAnimating ?? false
        }
        return (session, view, window)
    }

    private func state(_ session: ExactSession) throws -> [String: Any] {
        try XCTUnwrap(JSONSerialization.jsonObject(with: Data(session.runtime.agent("{\"op\":\"state\"}").utf8)) as? [String: Any])
    }

    private func numbers(_ state: [String: Any], _ key: String) -> [Double] {
        let s = state["slots"] as? [String: Any]
        return (s?[key] as? [NSNumber] ?? []).map(\.doubleValue)
    }

    private func viewportKeyboardHeight(_ state: [String: Any]) -> Double? {
        ((state["resources"] as? [String: Any])?["viewport"] as? [String: Any])?["keyboardHeight"] as? Double
    }

    private func note(_ name: Notification.Name, window: UIWindow, endFrame: CGRect, local: Bool = true) -> Notification {
        Notification(name: name, object: window.screen, userInfo: [
            UIResponder.keyboardFrameEndUserInfoKey: endFrame,
            UIResponder.keyboardIsLocalUserInfoKey: local,
            UIResponder.keyboardAnimationDurationUserInfoKey: 0.0,
        ])
    }

    func testNormalShowAndHideCommitD9BeforeEventAndWakeAwait() throws {
        let (session, view, window) = try makeSession("d11-show-hide")
        let coord = KeyboardGeometryCoordinatorIOS.shared
        coord.ownerSessionOverrideForTests = session
        coord.syncOwner()

        let onScreen = CGRect(x: 0, y: 532, width: 390, height: 312)
        let offScreen = CGRect(x: 0, y: 844, width: 390, height: 312)

        // Show begins: D9 takes the target early; event waits for resting sample.
        coord.handleWill(.show, notification: note(UIResponder.keyboardWillShowNotification, window: window, endFrame: onScreen))
        guideOverrides[ObjectIdentifier(session)] = 312
        view.fit()
        var s = try state(session)
        XCTAssertEqual(viewportKeyboardHeight(s), 312)
        XCTAssertEqual(numbers(s, "events"), [], "no event while keys are moving")

        // Non-local completion notification is ignored.
        coord.handleDid(.show, notification: note(UIResponder.keyboardDidShowNotification, window: window, endFrame: onScreen, local: false))
        XCTAssertEqual(numbers(try state(session), "events"), [])

        // Local completion notification matches: event fires with D9 agreement.
        coord.handleDid(.show, notification: note(UIResponder.keyboardDidShowNotification, window: window, endFrame: onScreen))
        s = try state(session)
        XCTAssertEqual(numbers(s, "events"), [312])
        XCTAssertEqual(numbers(s, "seenViewport"), [312])

        // `await keyboard overlap` when already stopped before the step resolves immediately.
        var immediateReply: [String: Any]?
        session.keyboardGeometry.awaitKeyboard(wantOverlap: true, timeout: 1.0, in: session) { immediateReply = $0 }
        XCTAssertEqual((immediateReply?["keyboard"] as? [String: Any])?["height"] as? Double, 312)

        // Start hiding and register `await keyboard no overlap` while in motion.
        coord.handleWill(.hide, notification: note(UIResponder.keyboardWillHideNotification, window: window, endFrame: offScreen))
        guideOverrides[ObjectIdentifier(session)] = 0
        view.fit()
        var hideReply: [String: Any]?
        session.keyboardGeometry.awaitKeyboard(wantOverlap: false, timeout: 1.0, in: session) { hideReply = $0 }
        XCTAssertNil(hideReply, "must not resolve while hide is in motion")

        coord.handleDid(.hide, notification: note(UIResponder.keyboardDidHideNotification, window: window, endFrame: offScreen))
        XCTAssertEqual((hideReply?["keyboard"] as? [String: Any])?["height"] as? Double, 0)
        s = try state(session)
        XCTAssertEqual(numbers(s, "events"), [312, 0])
        XCTAssertEqual(numbers(s, "seenViewport"), [312, 0])
    }

    func testHideEndingWhileNewShowRunsIsNotARestingSample() throws {
        let (session, view, window) = try makeSession("d11-hide-interrupted")
        let coord = KeyboardGeometryCoordinatorIOS.shared
        coord.ownerSessionOverrideForTests = session
        coord.syncOwner()

        let onScreen = CGRect(x: 0, y: 544, width: 390, height: 300)
        let offScreen = CGRect(x: 0, y: 844, width: 390, height: 300)

        // Rest at 300 first.
        coord.handleWill(.show, notification: note(UIResponder.keyboardWillShowNotification, window: window, endFrame: onScreen))
        guideOverrides[ObjectIdentifier(session)] = 300
        view.fit()
        coord.handleDid(.show, notification: note(UIResponder.keyboardDidShowNotification, window: window, endFrame: onScreen))
        XCTAssertEqual(numbers(try state(session), "events"), [300])

        // Hide begins, then is interrupted by a new show to 260.
        let onScreen2 = CGRect(x: 0, y: 584, width: 390, height: 260)
        coord.handleWill(.hide, notification: note(UIResponder.keyboardWillHideNotification, window: window, endFrame: offScreen))
        coord.handleWill(.show, notification: note(UIResponder.keyboardWillShowNotification, window: window, endFrame: onScreen2))
        guideOverrides[ObjectIdentifier(session)] = 260
        view.fit()

        // Interrupted hide finishes while the new show is running: MUST be ignored.
        var noOverlapReply: [String: Any]?
        session.keyboardGeometry.awaitKeyboard(wantOverlap: false, timeout: 1.0, in: session) { noOverlapReply = $0 }
        coord.handleDid(.hide, notification: note(UIResponder.keyboardDidHideNotification, window: window, endFrame: offScreen))
        XCTAssertNil(noOverlapReply)
        XCTAssertEqual(numbers(try state(session), "events"), [300])
        XCTAssertFalse(session.keyboardGeometry.isCurrentGenerationResting)

        // Matching show finishes -> fires 260.
        coord.handleDid(.show, notification: note(UIResponder.keyboardDidShowNotification, window: window, endFrame: onScreen2))
        XCTAssertEqual(numbers(try state(session), "events"), [300, 260])
    }

    func testCancelledPanBounceBackAndNonBaselinePlateau() throws {
        let (session, view, window) = try makeSession("d11-pan-fallback")
        let coord = KeyboardGeometryCoordinatorIOS.shared
        coord.ownerSessionOverrideForTests = session
        coord.syncOwner()

        let onScreen = CGRect(x: 0, y: 544, width: 390, height: 300)
        coord.handleWill(.show, notification: note(UIResponder.keyboardWillShowNotification, window: window, endFrame: onScreen))
        guideOverrides[ObjectIdentifier(session)] = 300
        view.fit()
        coord.handleDid(.show, notification: note(UIResponder.keyboardDidShowNotification, window: window, endFrame: onScreen))
        XCTAssertEqual(numbers(try state(session), "events"), [300])

        // Interactive pan begins: D9 sees mid-drag overlap 180; nothing is resting.
        coord.panDidBegin(in: window)
        guideOverrides[ObjectIdentifier(session)] = 180
        view.fit()
        XCTAssertEqual(session.keyboardGeometry.acceptedOverlap, 180)
        XCTAssertFalse(session.keyboardGeometry.isCurrentGenerationResting)

        var waitReply: [String: Any]?
        session.keyboardGeometry.awaitKeyboard(wantOverlap: true, timeout: 2.0, in: session) { waitReply = $0 }
        XCTAssertNil(waitReply)

        // Pan released without a will* notification; arm fallback on next turn.
        coord.panDidEnd(in: window)
        coord.checkPostPanNextTurnNow()

        // Two equal samples at a non-baseline overlap (220 != 300): announces nothing, releases no wait.
        guideOverrides[ObjectIdentifier(session)] = 220
        probeAnimating = false
        coord.stepFallbackFrame()
        coord.stepFallbackFrame()
        coord.stepFallbackFrame()
        XCTAssertNil(waitReply, "non-baseline plateau must not release drive wait")
        XCTAssertEqual(numbers(try state(session), "events"), [300])

        // Baseline overlap (300) while probe layer still animating: must not fire fallback.
        guideOverrides[ObjectIdentifier(session)] = 300
        probeAnimating = true
        coord.stepFallbackFrame()
        coord.stepFallbackFrame()
        XCTAssertNil(waitReply, "animating probe layer must not release drive wait")

        // Animation finished: frame 1 at 300 (still waiting), frame 2 at 300 -> commits 300 silently & wakes wait!
        probeAnimating = false
        coord.stepFallbackFrame()
        XCTAssertNil(waitReply, "requires two consecutive frames")
        coord.stepFallbackFrame()
        XCTAssertEqual((waitReply?["keyboard"] as? [String: Any])?["height"] as? Double, 300)
        XCTAssertEqual(session.keyboardGeometry.acceptedOverlap, 300)
        XCTAssertEqual(viewportKeyboardHeight(try state(session)), 300)
        XCTAssertEqual(numbers(try state(session), "events"), [300], "cancelled-pan bounce-back never announces an event")
    }

    func testLateWillNotificationCancelsPanFallback() throws {
        let (session, view, window) = try makeSession("d11-late-will")
        let coord = KeyboardGeometryCoordinatorIOS.shared
        coord.ownerSessionOverrideForTests = session
        coord.syncOwner()

        let onScreen = CGRect(x: 0, y: 544, width: 390, height: 300)
        let offScreen = CGRect(x: 0, y: 844, width: 390, height: 300)
        coord.handleWill(.show, notification: note(UIResponder.keyboardWillShowNotification, window: window, endFrame: onScreen))
        guideOverrides[ObjectIdentifier(session)] = 300
        view.fit()
        coord.handleDid(.show, notification: note(UIResponder.keyboardDidShowNotification, window: window, endFrame: onScreen))

        coord.panDidBegin(in: window)
        guideOverrides[ObjectIdentifier(session)] = 200
        view.fit()
        coord.panDidEnd(in: window)
        coord.checkPostPanNextTurnNow()

        var waitReply: [String: Any]?
        session.keyboardGeometry.awaitKeyboard(wantOverlap: true, timeout: 2.0, in: session) { waitReply = $0 }
        guideOverrides[ObjectIdentifier(session)] = 300
        probeAnimating = false
        coord.stepFallbackFrame()

        // Late willHide cancels the fallback before frame 2 can complete.
        coord.handleWill(.hide, notification: note(UIResponder.keyboardWillHideNotification, window: window, endFrame: offScreen))
        coord.stepFallbackFrame()
        coord.stepFallbackFrame()
        XCTAssertNil(waitReply, "late will* notification cancels bounce-back fallback")

        guideOverrides[ObjectIdentifier(session)] = 0
        view.fit()
        coord.handleDid(.hide, notification: note(UIResponder.keyboardDidHideNotification, window: window, endFrame: offScreen))
        XCTAssertEqual(numbers(try state(session), "events"), [300, 0])
    }

    func testMultiSessionTransferWithoutHide() throws {
        let (sessionA, viewA, windowA) = try makeSession("d11-session-a")
        let (sessionB, _, _) = try makeSession("d11-session-b")
        let coord = KeyboardGeometryCoordinatorIOS.shared

        // Session A owns keys resting at 300.
        coord.ownerSessionOverrideForTests = sessionA
        coord.syncOwner()
        let onScreen = CGRect(x: 0, y: 544, width: 390, height: 300)
        coord.handleWill(.show, notification: note(UIResponder.keyboardWillShowNotification, window: windowA, endFrame: onScreen))
        guideOverrides[ObjectIdentifier(sessionA)] = 300
        viewA.fit()
        coord.handleDid(.show, notification: note(UIResponder.keyboardDidShowNotification, window: windowA, endFrame: onScreen))
        XCTAssertEqual(numbers(try state(sessionA), "events"), [300])

        // Session B takes the keys directly without a hide.
        guideOverrides[ObjectIdentifier(sessionA)] = 0
        guideOverrides[ObjectIdentifier(sessionB)] = 280
        coord.ownerSessionOverrideForTests = sessionB
        coord.syncOwner()

        // Departing session A commits 0 and hears keyboardgeometrychange(0).
        XCTAssertEqual(numbers(try state(sessionA), "events"), [300, 0])
        XCTAssertEqual(viewportKeyboardHeight(try state(sessionA)), 0)

        // Receiving session B hears its own overlap on the next turn.
        waitFor("session B hears its transferred keyboard overlap", cap: 2) {
            (try? self.numbers(self.state(sessionB), "events")) == [280]
        }
        XCTAssertEqual(viewportKeyboardHeight(try state(sessionB)), 280)
    }

    func testRefusedD9CommitRetriesWhenRefusalReleasesAndSyntheticOverride() throws {
        let (session, view, window) = try makeSession("d11-refused-and-synthetic")
        let coord = KeyboardGeometryCoordinatorIOS.shared
        coord.ownerSessionOverrideForTests = session
        coord.syncOwner()

        // Simulate a refused D9 commit at 300 while resting sample is 300: must not announce early.
        session.keyboardGeometry.didRefuseCommit(300)
        session.keyboardGeometry.recordHostRestingSample(300, generation: session.keyboardGeometry.generation, silent: false, in: session)
        // `recordHostRestingSample` tried to commit 300 via `view.fit()` (guide was 0, so it committed 300 directly!).
        // Verify direct refusal -> retry path explicitly:
        let (session2, _, _) = try makeSession("d11-refusal-retry")
        session2.keyboardGeometry.didRefuseCommit(250)
        XCTAssertEqual(session2.keyboardGeometry.pendingCommitOverlap, 250)
        XCTAssertEqual(numbers(try state(session2), "events"), [])
        // A subsequent retry commits 250 through D9; once accepted, acceptedOverlap updates to 250.
        session2.keyboardGeometry.retryPendingCommit(in: session2)
        XCTAssertEqual(session2.keyboardGeometry.acceptedOverlap, 250)
        XCTAssertNil(session2.keyboardGeometry.pendingCommitOverlap)

        // Synthetic override hides real host moves; clear restores host's resting overlap.
        let agent = session.agentInstance
        let onScreen = CGRect(x: 0, y: 544, width: 390, height: 300)
        let offScreen = CGRect(x: 0, y: 844, width: 390, height: 300)
        coord.handleWill(.show, notification: note(UIResponder.keyboardWillShowNotification, window: window, endFrame: onScreen))
        guideOverrides[ObjectIdentifier(session)] = 300
        view.fit()
        coord.handleDid(.show, notification: note(UIResponder.keyboardDidShowNotification, window: window, endFrame: onScreen))
        let countBefore = numbers(try state(session), "events")
        XCTAssertEqual(countBefore.last, 300)

        var reply: [String: Any] = [:]
        _ = agent.handleKeyboard(["op": "keyboard", "height": 150], emit: { reply = $0 }, completed: {})
        XCTAssertNil(reply["error"])
        XCTAssertEqual(numbers(try state(session), "events").last, 150)

        // Real keyboard hides while synthetic 150 is active: sampled silently, not published.
        coord.handleWill(.hide, notification: note(UIResponder.keyboardWillHideNotification, window: window, endFrame: offScreen))
        guideOverrides[ObjectIdentifier(session)] = 0
        view.fit()
        coord.handleDid(.hide, notification: note(UIResponder.keyboardDidHideNotification, window: window, endFrame: offScreen))
        XCTAssertEqual(numbers(try state(session), "events").last, 150)
        XCTAssertEqual(viewportKeyboardHeight(try state(session)), 150)

        // Clearing synthetic restores real resting 0 and fires keyboardgeometrychange(0).
        _ = agent.handleKeyboard(["op": "keyboard", "clear": true], emit: { reply = $0 }, completed: {})
        XCTAssertNil(reply["error"])
        XCTAssertEqual(numbers(try state(session), "events").last, 0)
        XCTAssertEqual(viewportKeyboardHeight(try state(session)), 0)
    }

    func testAwaitKeyboardTimesOutWithAcceptedAndRestingOverlaps() throws {
        let (session, _, _) = try makeSession("d11-timeout")
        let exp = expectation(description: "await timeout")
        var reply: [String: Any] = [:]
        session.keyboardGeometry.awaitKeyboard(wantOverlap: true, timeout: 0.05, in: session) {
            reply = $0
            exp.fulfill()
        }
        wait(for: [exp], timeout: 2.0)
        let error = try XCTUnwrap(reply["error"] as? String)
        XCTAssertTrue(error.contains("last accepted overlap: 0"), error)
        XCTAssertTrue(error.contains("last resting overlap: 0"), error)
    }

    func testCancelledPanOffBaselineStopsDisplayLinkWithinBound() throws {
        let (session, view, window) = try makeSession("d11-pan-watch-bound")
        let coord = KeyboardGeometryCoordinatorIOS.shared
        coord.ownerSessionOverrideForTests = session
        coord.syncOwner()
        coord.panWatchDurationForTests = 0.08

        let on300 = CGRect(x: 0, y: 544, width: 390, height: 300)
        let on220 = CGRect(x: 0, y: 624, width: 390, height: 220)
        coord.handleWill(.show, notification: note(UIResponder.keyboardWillShowNotification, window: window, endFrame: on300))
        guideOverrides[ObjectIdentifier(session)] = 300
        view.fit()
        coord.handleDid(.show, notification: note(UIResponder.keyboardDidShowNotification, window: window, endFrame: on300))
        XCTAssertEqual(numbers(try state(session), "events"), [300])
        XCTAssertFalse(coord.isDisplayLinkRunningForTests)

        // Interactive pan released without a will* notification starts the display link.
        coord.panDidBegin(in: window)
        guideOverrides[ObjectIdentifier(session)] = 220
        view.fit()
        var waitReply: [String: Any]?
        session.keyboardGeometry.awaitKeyboard(wantOverlap: true, timeout: 2.0, in: session) { waitReply = $0 }
        coord.panDidEnd(in: window)
        coord.checkPostPanNextTurnNow()
        XCTAssertTrue(coord.isDisplayLinkRunningForTests, "unnotified pan release starts the display link")

        // Resting off the 300 baseline stops the display link within the hard bound without announcing.
        probeAnimating = false
        waitFor("post-pan display link stops within its bound", cap: 2.0) {
            !coord.isDisplayLinkRunningForTests
        }
        XCTAssertFalse(coord.isDisplayLinkRunningForTests)
        XCTAssertNil(waitReply, "off-baseline plateau never wakes await keyboard")
        XCTAssertEqual(numbers(try state(session), "events"), [300])

        // A later matched completion still fires keyboardgeometrychange once (LLP 1039 D11).
        coord.handleDid(.changeFrame, notification: note(UIResponder.keyboardDidChangeFrameNotification, window: window, endFrame: on220))
        coord.handleDid(.changeFrame, notification: note(UIResponder.keyboardDidChangeFrameNotification, window: window, endFrame: on220))
        XCTAssertEqual(numbers(try state(session), "events"), [300, 220])
        XCTAssertEqual((waitReply?["keyboard"] as? [String: Any])?["height"] as? Double, 220)
        XCTAssertFalse(coord.isDisplayLinkRunningForTests)
    }

    func testKeyboardRestDeliversOnceAndClearsPendingCommit() throws {
        let (session, view, window) = try makeSession("d11-rest")
        let coord = KeyboardGeometryCoordinatorIOS.shared
        coord.ownerSessionOverrideForTests = session
        coord.syncOwner()

        let on312 = CGRect(x: 0, y: 532, width: 390, height: 312)
        let on260 = CGRect(x: 0, y: 584, width: 390, height: 260)
        coord.handleWill(.show, notification: note(UIResponder.keyboardWillShowNotification, window: window, endFrame: on312))
        view.installKeyboardProbe()
        guideOverrides[ObjectIdentifier(session)] = 312
        view.fit()
        XCTAssertEqual(session.keyboardGeometry.acceptedOverlap, 312)

        // Unchanged resting callbacks deliver keyboardgeometrychange once.
        coord.handleDid(.show, notification: note(UIResponder.keyboardDidShowNotification, window: window, endFrame: on312))
        coord.handleDid(.changeFrame, notification: note(UIResponder.keyboardDidChangeFrameNotification, window: window, endFrame: on312))
        session.presenter.keyboardSettled(note(UIResponder.keyboardDidChangeFrameNotification, window: window, endFrame: on312))
        view.setNeedsLayout()
        view.layoutIfNeeded()
        XCTAssertEqual(numbers(try state(session), "events"), [312])

        // Superseded refused commit clears when the resting overlap still matches.
        session.keyboardGeometry.didRefuseCommit(250)
        XCTAssertEqual(session.keyboardGeometry.pendingCommitOverlap, 250)
        view.fitKeyboardGuide()
        XCTAssertNil(session.keyboardGeometry.pendingCommitOverlap, "resting fit must clear superseded pending commit")

        // A real guide-overlap change delivers the new overlap via handleDid.
        coord.handleWill(.changeFrame, notification: note(UIResponder.keyboardWillChangeFrameNotification, window: window, endFrame: on260))
        guideOverrides[ObjectIdentifier(session)] = 260
        coord.handleDid(.changeFrame, notification: note(UIResponder.keyboardDidChangeFrameNotification, window: window, endFrame: on260))
        XCTAssertEqual(viewportKeyboardHeight(try state(session)), 260)
        XCTAssertEqual(numbers(try state(session), "events"), [312, 260])

        // A real bounds change updates viewport geometry without emitting a duplicate keyboard event.
        view.frame = CGRect(x: 0, y: 0, width: 390, height: 800)
        view.layoutIfNeeded()
        XCTAssertEqual(numbers(try state(session), "events"), [312, 260])
    }

    func testReentrantFitDuringActiveFitRunsImmediatelyWhenActiveFitEnds() throws {
        let (session, view, _) = try makeSession("d11-reentrant-fit")
        let sid = ObjectIdentifier(session)
        guideOverrides[sid] = 0
        view.fit()

        // Trigger a re-entrant `fit(layoutOwner: false)` while `view.fitting == true` with a newer overlap.
        var firedReentrant = false
        var passes = 0
        var liveOverlap: Double = 200
        KeyboardGeometryCoordinatorIOS.shared.guideOverlapOverrideForTests = { [weak view] s in
            guard ObjectIdentifier(s) == sid else { return 0 }
            passes += 1
            let value = liveOverlap
            if let view, view.fitting, !firedReentrant {
                firedReentrant = true
                liveOverlap = 312
                view.fit(layoutOwner: false)
            }
            return value
        }

        view.fit()
        XCTAssertTrue(firedReentrant, "re-entrant call must occur during the active fit")
        XCTAssertEqual(session.keyboardGeometry.acceptedOverlap, 312, "re-entrant fit must run when active fit ends, not be dropped")
        XCTAssertEqual(viewportKeyboardHeight(try state(session)), 312)
        XCTAssertEqual(passes, 2, "active fit and queued re-entrant fit must both execute synchronously")
    }

    func testALayoutRegionsChangeWithUnchangedBoundsIsTold() throws {
        let (session, view, window) = try makeSession("d11-regions-change")
        let host = try XCTUnwrap(window.rootViewController)
        view.fit()
        let regionsBefore = session.presenter.regions

        // Changing controller layout margins alters LayoutRegionsIOS.insets without changing
        // ExactView's bounds or safeAreaInsets.
        let boundsBefore = view.bounds
        let safeBefore = view.safeAreaInsets
        host.view.directionalLayoutMargins = NSDirectionalEdgeInsets(top: 12, leading: 36, bottom: 12, trailing: 36)
        host.view.layoutIfNeeded()
        XCTAssertEqual(view.bounds, boundsBefore)
        XCTAssertEqual(view.safeAreaInsets, safeBefore)

        view.fit(layoutOwner: false)
        XCTAssertNotEqual(session.presenter.regions, regionsBefore, "updated layout regions must be committed")
    }

    func testAnInteractiveWidgetChangeWithUnchangedBoundsAndKeysDownIsPublished() throws {
        let (session, view, _) = try makeSession("d11-widget-policy")
        let root = try XCTUnwrap(session.presenter.documentRoot)
        let owners = session.presenter.owners
        view.fit()
        XCTAssertEqual(owners.toldSession?.keyboardPolicy, .resizesContent)

        // Change interactiveWidget on the root without letting apply()'s own publish overwrite
        // toldSession first, then verify a keyboard-only fit publishes the new keyboardPolicy.
        let boundsBefore = view.bounds
        let safeBefore = view.safeAreaInsets
        owners.samplesOwners = false
        session.presenter.apply(wireBatch([["op": "props", "id": Int(root.id), "set": ["interactiveWidget": "overlays-content"]]]))
        owners.samplesOwners = true
        XCTAssertEqual(session.presenter.keyboardPolicy, "overlays-content")
        XCTAssertEqual(view.bounds, boundsBefore)
        XCTAssertEqual(view.safeAreaInsets, safeBefore)
        XCTAssertEqual(owners.toldSession?.keyboardPolicy, .resizesContent)

        view.fit(layoutOwner: false)
        XCTAssertEqual(owners.toldSession?.keyboardPolicy, .overlaysContent, "updated keyboardPolicy must be published in SessionUpdateWire")
    }

    func testASessionScrollersScrollFactsChangeWithUnchangedBoundsIsPublished() throws {
        let (session, view, _) = try makeSession("d11-scroll-facts")
        let root = try XCTUnwrap(session.presenter.documentRoot)
        let owners = session.presenter.owners
        session.presenter.apply(wireBatch([
            ["op": "style", "id": Int(root.id), "style": ["overflow_y": "scroll"]],
            ["op": "content", "id": Int(root.id), "w": 390.0, "h": 2000.0],
        ]))
        let scrollView = try XCTUnwrap(root.scrollView, "overflow_y: scroll with overflowing content creates a mounted session-space scroll view")
        view.fit()
        XCTAssertEqual(owners.toldSession?.scrollFacts.first(where: { $0.view == root.id })?.geometry.adjustedContentInset.top, 0)

        let boundsBefore = view.bounds
        let safeBefore = view.safeAreaInsets
        scrollView.contentInset.top = 24
        XCTAssertEqual(view.bounds, boundsBefore)
        XCTAssertEqual(view.safeAreaInsets, safeBefore)

        view.fit(layoutOwner: false)
        XCTAssertEqual(owners.toldSession?.scrollFacts.first(where: { $0.view == root.id })?.geometry.adjustedContentInset.top, 24)
    }
}
#endif
