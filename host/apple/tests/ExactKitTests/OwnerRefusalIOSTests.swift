#if os(iOS)
@testable import ExactCore
@testable import ExactKit
@testable import ExactNavigation
import UIKit
import XCTest

/// A refused runtime call costs one telling (`changesNothing` skips full presentation while logging the error),
/// rolls back view geometry, owner updates and native target records, and never re-enters `owners.publish()`.
@MainActor
final class OwnerRefusalIOSTests: XCTestCase {
    private var window: UIWindow?
    private var sessions: [ExactSession] = []
    private var sessionView: ExactView?

    override func tearDown() {
        for session in sessions { session.destroy() }
        sessions = []
        sessionView = nil
        window?.isHidden = true
        window = nil
        super.tearDown()
    }

    private func fixture() throws -> ExactSession {
        let env = ProcessInfo.processInfo.environment
        let path = try XCTUnwrap(env["EXACT_FIXTURE_PLAN"], "build.mjs --test --ios compiles EXACT_FIXTURE_PLAN")
        let plan = try Data(contentsOf: URL(fileURLWithPath: path))
        let session = ExactApp.shared.makeSession(label: "owner-refusal")
        sessions.append(session)
        let view = ExactView(session: session)
        sessionView = view
        let host = UIViewController()
        let scene = UIApplication.shared.connectedScenes.first as? UIWindowScene
        let window = scene.map { UIWindow(windowScene: $0) } ?? UIWindow(frame: CGRect(x: 0, y: 0, width: 402, height: 874))
        let size = window.bounds.size
        window.rootViewController = host
        window.makeKeyAndVisible()
        host.view.addSubview(view)
        self.window = window
        XCTAssertNil(session.boot(plan: plan, size: size).error)
        view.frame = host.view.bounds
        view.layoutIfNeeded()
        let deadline = Date().addingTimeInterval(5)
        while session.presenter.navigation.primaryOwner == nil, Date() < deadline {
            RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.02))
        }
        return session
    }

    func testARefusedOwnerCallDoesNotReenterApplyOrSpin() throws {
        let session = try fixture()
        let owners = session.presenter.owners
        let deadline = Date().addingTimeInterval(5)
        while (owners.told.isEmpty || Agent(session: session).nativeInFlight()) && Date() < deadline {
            RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.02))
        }
        XCTAssertFalse(owners.told.isEmpty)
        // Pause the fixture's wall clock so periodic timer/progress ticks cannot mask or confound
        // whether a refused owner call re-enters presentation or owner publication.
        session.clock = session.now()
        RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.02))

        // A real runtime refusal carries `refused == true` and an error string; `changesNothing` must skip
        // full presentation so `applyUnlessEmpty` logs it without re-publishing owners in a tight loop.
        let refused = session.runtime.blocks(Data([0xFF]))
        XCTAssertTrue(refused.refused)
        XCTAssertNotNil(refused.error)
        XCTAssertTrue(session.changesNothing(refused), "an empty refused error batch must not trigger a presentation pass")

        var skippedLogs = 0
        session.onSkippedLogForTests = { _, _ in skippedLogs += 1 }
        defer { session.onSkippedLogForTests = nil }
        let appliedBefore = session.appliedBatches
        let takesBefore = owners.testTakeCount
        owners.applyFromOwners(resizedOwners: []) { session.applyUnlessEmpty(refused, scrolled: true) }
        RunLoop.main.run(until: Date().addingTimeInterval(0.1))
        XCTAssertEqual(skippedLogs, 1, "the refused batch still passes through logSkipped")
        XCTAssertEqual(session.appliedBatches, appliedBefore, "no presentation pass runs for a refused empty batch")
        XCTAssertEqual(owners.testTakeCount, takesBefore, "a refused call must not re-publish and retry at once")
    }

    func testARefusedCallRollsBackNativeTargetRecordsAndViewGeometry() throws {
        let session = try fixture()
        let view = try XCTUnwrap(sessionView)
        let owners = session.presenter.owners
        let targetView = UIView(frame: CGRect(x: 10, y: 20, width: 80, height: 40))
        view.addSubview(targetView)
        let registration = try ExactNativeTarget.register(name: "panel", view: targetView, in: session)
        defer { withExtendedLifetime(registration) {} }

        let deadline = Date().addingTimeInterval(5)
        while Date() < deadline {
            RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.02))
            if ExactNativeTarget.changed(in: session).isEmpty { break }
        }

        // Moving the registered view yields a pending native target record; a refused owner take must restore `told`.
        targetView.frame = CGRect(x: 30, y: 40, width: 120, height: 60)
        let records = owners.takeChanges()
        XCTAssertFalse(records.isEmpty)
        XCTAssertTrue(ExactNativeTarget.changed(in: session).isEmpty, "takeChanges advanced target told")
        var bad = Runtime.ViewChange()
        bad.size = .zero
        bad.blocks = records
        let appliedBefore = session.appliedBatches
        XCTAssertTrue(session.view(bad), "empty viewport size refuses the change whole")
        owners.callRefused()
        XCTAssertEqual(session.appliedBatches, appliedBefore, "refused view change skips presentation")
        XCTAssertFalse(ExactNativeTarget.changed(in: session).isEmpty, "callRefused restores target told so the next telling sends it")

        // A refused `ExactView.fitSession` (busy during re-entrant owner callback) must roll back `lastSize`
        // so the subsequent layout at the new width actually reports the new viewport width.
        let fullWidth = view.bounds.width
        let halfFrame = CGRect(x: 0, y: 0, width: floor(fullWidth / 2), height: view.bounds.height)
        Owner.shared.sync {
            Owner.shared.callMain {
                MainActor.assumeIsolated {
                    view.frame = halfFrame
                    view.layoutIfNeeded()
                }
            }
        }
        XCTAssertEqual(try XCTUnwrap(session.committedViewportSize).width, fullWidth, accuracy: 0.5,
                       "busy fitSession did not commit the half width")
        // Triggering layout again at the same halfFrame must now commit it because `lastSize` was rolled back.
        view.setNeedsLayout()
        view.layoutIfNeeded()
        XCTAssertEqual(try XCTUnwrap(session.committedViewportSize).width, halfFrame.width, accuracy: 0.5,
                       "rolled-back lastSize allows the next layout pass to report the half width")
    }

    /// A view/segments call held by the runtime (`batch.held == true`, `batch.error == nil`) must not
    /// advance `presenter.fold`, and a refused `fitSession` must roll back `fittedSize` so
    /// `fitAheadOfLayout()` (e.g. after `sizeTransitionBegins` or trait changes) retries the resize.
    func testRefusedFitRollsBackFittedSizeAndHeldCallsLeaveFoldUnchanged() throws {
        final class HoldOnLayoutView: UIView {
            var onLayout: (() -> Void)?
            override func layoutSubviews() {
                super.layoutSubviews()
                if let fire = onLayout {
                    onLayout = nil
                    fire()
                }
            }
        }

        let session = try fixture()
        defer {
            session.runtime.held = false
            _ = session.runtime.takeHeldCalls()
        }
        let view = try XCTUnwrap(sessionView)
        let owner = try XCTUnwrap(session.presenter.navigation.primaryOwner)

        // 1. Held `session.view(_:fold:)`, `session.segments(_:)`, and `ExactView.prefer(_:)` carry
        // `batch.error == nil` yet must leave `presenter.fold` and `agentFold` unchanged.
        let folded = ViewportFold(
            posture: "folded",
            cols: 2,
            rows: 1,
            rects: [
                CGRect(x: 0, y: 0, width: 200, height: 800),
                CGRect(x: 202, y: 0, width: 200, height: 800),
            ]
        )
        XCTAssertEqual(session.presenter.fold, .flat)
        session.runtime.held = true
        var heldViewChange = Runtime.ViewChange()
        heldViewChange.size = CGSize(width: 402, height: 800)
        XCTAssertTrue(session.view(heldViewChange, fold: folded), "held runtime refuses session.view")
        XCTAssertEqual(session.presenter.fold, .flat, "held session.view must not advance presenter.fold")

        XCTAssertNotNil(session.segments(folded), "held session.segments reports refusal")
        XCTAssertEqual(session.presenter.fold, .flat, "held session.segments must not advance presenter.fold")

        XCTAssertNotNil(view.prefer(folded), "held ExactView.prefer reports refusal")
        XCTAssertNil(view.agentFold, "held ExactView.prefer rolls back agentFold")
        XCTAssertEqual(session.presenter.fold, .flat, "held ExactView.prefer leaves presenter.fold unchanged")
        session.runtime.held = false
        _ = session.runtime.takeHeldCalls()

        // 2. When `fitSession` reaches `session.segments` and that call is held, `lastFold` must not
        // advance so the next layout retries and updates `presenter.fold`.
        XCTAssertNil(view.prefer(folded))
        XCTAssertEqual(session.presenter.fold, folded)
        session.presenter.hasFold = true
        defer { session.presenter.hasFold = false }
        var armedHold = false
        session.onApplyForTests = { _ in
            if !armedHold {
                armedHold = true
                session.runtime.held = true
            }
        }
        defer { session.onApplyForTests = nil }
        let slightlyNarrower = CGRect(x: 0, y: 0, width: view.bounds.width - 2, height: view.bounds.height)
        view.frame = slightlyNarrower
        view.layoutIfNeeded()
        XCTAssertTrue(armedHold, "session.view apply fired and held the runtime before session.segments")
        XCTAssertEqual(session.presenter.fold, folded, "held fitSession segments leaves presenter.fold at folded")
        session.onApplyForTests = nil
        session.runtime.held = false
        _ = session.runtime.takeHeldCalls()
        view.setNeedsLayout()
        view.layoutIfNeeded()
        XCTAssertEqual(session.presenter.fold, .flat, "unadvanced lastFold allows the next layout to commit .flat")

        // 3. When `fitSession` reaches `session.view` and is refused, `fittedSize` must stay uncommitted so
        // `fitAheadOfLayout()` still sees `bounds.size != fittedSize` and commits the resize once unheld.
        let fullWidth = view.bounds.width
        let halfFrame = CGRect(x: 0, y: 0, width: floor(fullWidth / 2), height: view.bounds.height)
        let probe = HoldOnLayoutView(frame: owner.view.bounds)
        probe.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        owner.view.addSubview(probe)
        defer { probe.removeFromSuperview() }
        probe.onLayout = { session.runtime.held = true }

        view.frame = halfFrame
        view.layoutIfNeeded()
        XCTAssertTrue(session.runtime.held, "probe layout held the runtime during fitSession")
        XCTAssertEqual(try XCTUnwrap(session.committedViewportSize).width, fullWidth, accuracy: 0.5,
                       "refused fitSession must not commit the half width")

        session.runtime.held = false
        _ = session.runtime.takeHeldCalls()

        // `tintColorDidChange()` calls `fitAheadOfLayout()`, which gates on `bounds.size != fittedSize`.
        view.tintColorDidChange()
        XCTAssertEqual(try XCTUnwrap(session.committedViewportSize).width, halfFrame.width, accuracy: 0.5,
                       "uncommitted fittedSize allows fitAheadOfLayout() to commit the half width")
    }
}
#endif
