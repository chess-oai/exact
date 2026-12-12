import QuartzCore
import XCTest
#if os(iOS)
import UIKit
#endif
@testable import ExactCore
@testable import ExactKit

final class LaunchServiceTests: XCTestCase {
    #if os(iOS)
    func testAnEarlyWorldPresentationIsKeptUntilTheTreePresents() throws {
        let launch = ExactLaunch()
        var said: [String] = []
        launch.observeLog = { said.append($0) }
        let session = ExactApp.shared.makeSession(label: "early-world-presentation")
        defer { launch.link?.invalidate(); session.destroy() }
        launch.delegateInit()
        launch.didFinishLaunching()
        launch.bootEntered(session)
        launch.treeApplied(session, path: "/")
        // The GPU's completed drawable can be reported before UIKit draws the root.
        launch.worldPresented()
        XCTAssertNil(launch.marks[.world])
        launch.drawn(session)
        launch.link?.isPaused = true
        let commit = try XCTUnwrap(launch.marks[.commit])
        launch.frame(Vsync(at: commit, interval: 1.0 / 60))
        let present = try XCTUnwrap(launch.marks[.present])
        XCTAssertEqual(launch.marks[.world], present)
        launch.worldPresented()
        XCTAssertEqual(launch.marks[.world], present, "later frames keep the first mark")
        let process = try XCTUnwrap(launch.marks[.process])
        XCTAssertEqual(said.filter { $0.hasPrefix("world ") }, ["world \(String(format: "%.1f", (present - process) * 1000))"],
                       "said once, when the tree's first pixel lets the mark land")
    }

    func testAWorldPresentationAfterFirstPixelKeepsItsOwnTime() throws {
        let launch = ExactLaunch()
        var said: [String] = []
        launch.observeLog = { said.append($0) }
        let session = ExactApp.shared.makeSession(label: "late-world-presentation")
        defer { launch.link?.invalidate(); session.destroy() }
        launch.delegateInit()
        launch.didFinishLaunching()
        launch.bootEntered(session)
        launch.treeApplied(session, path: "/")
        launch.drawn(session)
        launch.link?.isPaused = true
        let commit = try XCTUnwrap(launch.marks[.commit])
        launch.frame(Vsync(at: commit, interval: 1.0 / 60))
        let present = try XCTUnwrap(launch.marks[.present])
        waitFor("the first-pixel timestamp to pass") { CACurrentMediaTime() > present }
        let before = CACurrentMediaTime()
        launch.worldPresented()
        let world = try XCTUnwrap(launch.marks[.world])
        XCTAssertGreaterThan(world, present)
        XCTAssertGreaterThanOrEqual(world, before)
        XCTAssertLessThanOrEqual(world, CACurrentMediaTime())
        launch.worldPresented()
        XCTAssertEqual(launch.marks[.world], world, "later frames keep the first mark")
        // The observer says the canvas's first frame once, on the startup line's clock (ms since `process`).
        let process = try XCTUnwrap(launch.marks[.process])
        XCTAssertEqual(said.filter { $0.hasPrefix("world ") }, ["world \(String(format: "%.1f", (world - process) * 1000))"])
    }

    func testAnInterruptedCommitKeepsWatchingUntilItsPresentation() {
        let launch = ExactLaunch()
        let session = ExactApp.shared.makeSession(label: "interrupted-launch")
        // Bring the app back to the foreground as the test ends, and let `AppBackground` read UIKit again: it keeps the
        // edge it last heard, and later tests in the process would read the page hidden
        defer {
            launch.link?.invalidate()
            session.destroy()
            NotificationCenter.default.post(name: UIApplication.willEnterForegroundNotification, object: nil)
            AppBackground.invalidate()
        }
        launch.delegateInit()
        launch.didFinishLaunching()
        launch.bootEntered(session)
        launch.treeApplied(session, path: "/")
        launch.drawn(session)
        NotificationCenter.default.post(name: UIApplication.didEnterBackgroundNotification, object: nil)
        XCTAssertNotNil(launch.link, "the committed frame still needs its first vsync")
        waitFor("the interrupted launch's first presentation") { launch.marks[.present] != nil }
        XCTAssertNil(launch.link, "the interrupted launch stops watching after first pixel")
    }
    #endif

    /// A settled screen becomes interactive at the next vsync, confirmed by
    /// the display link's callback for it. Work that ends without changing
    /// the screen after that vsync, before a late callback, leaves the mark
    /// there; a repeating timer whose action writes nothing visible could
    /// otherwise move it a frame later every period. The test supplies the
    /// frames, so the link's own callbacks are paused.
    func testWorkEndingWithoutAChangeKeepsTheSettledVsync() throws {
        let (launch, session, candidate) = try settlingLaunch("settled-launch")
        launch.workEnded(session)
        waitForEvaluation("the evaluation after the work ended", launch)
        XCTAssertEqual(launch.candidate, candidate, "work that changed nothing does not move the candidate")
        launch.frame(Vsync(at: candidate, interval: 1.0 / 60))
        waitFor("the owner's answer that confirms it") { launch.ttiOutcome != nil }
        XCTAssertEqual(launch.ttiOutcome, "settled")
        XCTAssertEqual(launch.marks[.interactive], candidate)
    }

    func testAnInertOrientationRequestKeepsTheSettledVsync() throws {
        let (launch, session, candidate) = try settlingLaunch("settled-orientation")
        var batch = wireBatch([])
        batch.orientation = .init()
        batch.orientation?.types = 1
        session.applyUnlessEmpty(batch)
        launch.applied(session, batch)
        launch.workEnded(session)
        waitForEvaluation("the evaluation after the orientation request", launch)
        XCTAssertEqual(session.presenter.orientationLock.mask, 0)
        XCTAssertFalse(session.presenter.orientationLock.locked)
        XCTAssertEqual(launch.candidate, candidate)
        launch.frame(Vsync(at: candidate, interval: 1.0 / 60))
        waitFor("the owner's answer that confirms it") { launch.ttiOutcome != nil }
        XCTAssertEqual(launch.marks[.interactive], candidate)
    }

    /// A batch that changes the screen with no ops, such as a control's
    /// viewless contents, moves the mark to the vsync that shows it, as a
    /// batch with ops does.
    func testAChangeWithNoOpsMovesTheSettledVsync() throws {
        let (launch, session, candidate) = try settlingLaunch("settled-controls")
        var controls = wireBatch([])
        controls.controls = true
        launch.applied(session, controls)
        launch.workEnded(session)
        waitFor("the evaluation after the change") { launch.candidate != nil }
        let moved = try XCTUnwrap(launch.candidate, "the change sets a new candidate")
        XCTAssertGreaterThan(moved, candidate, "the change shows at a later vsync")
        launch.frame(Vsync(at: candidate, interval: 1.0 / 60))
        XCTAssertNil(launch.ttiOutcome, "the old candidate's vsync is before the change shows")
        launch.frame(Vsync(at: moved, interval: 1.0 / 60))
        waitFor("the owner's answer that confirms it") { launch.ttiOutcome != nil }
        XCTAssertEqual(launch.marks[.interactive], moved)
    }

    /// LLP 1072 T3: two metric reads on the way at once each answer, with
    /// nothing outstanding: neither is work that follows the other.
    func testTwoLedgerReadsAtOnceBothAnswer() throws {
        let session = ExactApp.shared.makeSession(label: "two-ledger-reads")
        defer { session.destroy() }
        XCTAssertNil(session.boot(plan: try fixturePlan("STILL_PAGE"), size: CGSize(width: 400, height: 800)).error)
        settleViewlessSession(session)
        var answers: [ExactLaunch.Ledger?] = []
        for _ in 0..<2 { ExactLaunch.readLedger(session) { answers.append($0) } }
        waitFor("both reads answer", cap: 10) { answers.count == 2 }
        XCTAssertEqual(answers.compactMap { $0?.items }, [[], []])
    }

    /// The evaluation that ended work asks for: its turn, then the owner's
    /// answers to its reads.
    private func waitForEvaluation(_ what: String, _ launch: ExactLaunch) {
        waitForMainQueue(what)
        waitFor(what) { launch.reads == 0 }
    }

    /// A launch presented and activated with a change on screen and nothing
    /// outstanding, its candidate's vsync passed and not yet confirmed.
    private func settlingLaunch(_ label: String) throws -> (ExactLaunch, ExactSession, Double) {
        let launch = ExactLaunch()
        let session = ExactApp.shared.makeSession(label: label)
        addTeardownBlock { launch.link?.invalidate(); session.destroy() }
        XCTAssertNil(session.boot(plan: try fixturePlan("STILL_PAGE"), size: CGSize(width: 400, height: 800)).error)
        // Settle the session first: this launch evaluates only when the test says (`ExactLaunch.shared` hears the
        // session's work end), so work in flight when it evaluates, such as the tick that hears the page's first present,
        // would leave the candidate unset with nothing to evaluate again when it lands
        settleViewlessSession(session)
        launch.delegateInit()
        launch.didFinishLaunching()
        launch.bootEntered(session)
        launch.treeApplied(session, path: "/")
        var batch = wireBatch([])
        batch.ops = [BatchOp(op: .props, nodeID: 1)]
        launch.applied(session, batch)
        launch.drawn(session)
        launch.link?.isPaused = true
        let commit = try XCTUnwrap(launch.marks[.commit])
        launch.frame(Vsync(at: commit, interval: 1.0 / 60))
        XCTAssertNotNil(launch.marks[.present])
        waitForMainQueue("the evaluation after the first frame, which activation holds")
        launch.activated(session, ok: true)
        waitFor("the evaluation that finds nothing outstanding") { launch.candidate != nil }
        let candidate = try XCTUnwrap(launch.candidate, "the screen changed, so it settles at the next vsync")
        waitFor("the candidate's vsync to pass") { CACurrentMediaTime() > candidate }
        return (launch, session, candidate)
    }

    func testSuppressedLaunchesStillWaitForFirstPixelBeforeLoadingServices() {
        for when in [ExactServiceLoad.afterFirstPixel, .afterStartup] {
            XCTAssertFalse(ExactLaunch.serviceIsReady(when, presented: false, settled: false, suppressed: true), "prewarming and agent launches have not shown a frame")
            XCTAssertTrue(ExactLaunch.serviceIsReady(when, presented: true, settled: false, suppressed: true), "a suppressed launch can load once it has shown a frame")
        }
        XCTAssertFalse(ExactLaunch.serviceIsReady(.afterStartup, presented: false, settled: true, suppressed: false), "failed activation does not load a service before first pixel")
        XCTAssertTrue(ExactLaunch.serviceIsReady(.afterFirstPixel, presented: true, settled: false, suppressed: false))
        XCTAssertFalse(ExactLaunch.serviceIsReady(.afterStartup, presented: true, settled: false, suppressed: false), "normal startup still waits for interactivity")
        XCTAssertTrue(ExactLaunch.serviceIsReady(.afterStartup, presented: true, settled: true, suppressed: false))
    }

    func testLaunchPreloadEntryPointsSanitizeEnvironmentBeforeStartingPreloads() {
        let saved = ExactLaunch.preloadEntry
        defer { ExactLaunch.preloadEntry = saved }

        var events: [String] = []
        var entry = ExactLaunch.PreloadEntry()
        entry.sanitize = { events.append("sanitize") }
        entry.begin = { _ in events.append("begin") }
        entry.launched = { _ in events.append("launched") }
        entry.opened = { events.append("opened") }
        ExactLaunch.preloadEntry = entry

        let launch = ExactLaunch()
        launch.main()
        XCTAssertEqual(events, ["sanitize", "begin"])

        events.removeAll()
        launch.delegateInit()
        XCTAssertEqual(events, ["sanitize", "launched"])

        events.removeAll()
        launch.opened()
        XCTAssertEqual(events, ["sanitize", "opened"])

        events.removeAll()
        ExactLaunch.beginPreloads()
        XCTAssertEqual(events, ["sanitize", "begin"])
    }

    /// A completion that installs new pixels without a batch (such as an SVG
    /// picture or canvas replay) after the candidate's vsync and before the
    /// confirmation read clears the candidate so TTI moves to the vsync that
    /// shows it.
    func testWorkEndingWithAScreenChangeClearsTheSettledCandidate() throws {
        let (launch, session, candidate) = try settlingLaunch("settled-screen-change")
        launch.workEnded(session, changedScreen: true)
        XCTAssertNil(launch.candidate, "a showing completion clears the stale candidate immediately")
        // A confirmation tick for the old candidate before the new evaluation lands must not confirm it.
        launch.frame(Vsync(at: candidate, interval: 1.0 / 60))
        XCTAssertNil(launch.ttiOutcome, "the old candidate's vsync is not confirmed after a picture lands")
        waitFor("the evaluation after the screen-changing completion") { launch.candidate != nil }
        let moved = try XCTUnwrap(launch.candidate, "a new candidate follows the screen change")
        XCTAssertGreaterThan(moved, candidate, "the new candidate is after the stale vsync")
        launch.frame(Vsync(at: moved, interval: 1.0 / 60))
        waitFor("the owner's answer that confirms the moved candidate") { launch.ttiOutcome != nil }
        XCTAssertEqual(launch.ttiOutcome, "settled")
        XCTAssertEqual(launch.marks[.interactive], moved)
    }

    /// Cold back swipe TTI (#1375): take the quietness baseline at `shown` and
    /// leave out the `applyNow` that reports the router change.
    func testColdBackSwipeTTIUsesShownWhenQuietAndLedgerTimeWhenWorkEnded() throws {
        let session = ExactApp.shared.makeSession(label: "cold-back-swipe-tti")
        defer { session.destroy() }
        XCTAssertNil(session.boot(plan: try fixturePlan("STILL_PAGE"), size: CGSize(width: 400, height: 800)).error)
        settleViewlessSession(session)

        let marks = NavigationMarks.shared
        // Seed the launch route so later platform transitions are cold navigations.
        session.applyNow(wireBatch([["op": "router", "top": 1, "pattern": "/"]]))

        func beginPlatformSwipe() throws {
            marks.platformBeganShowing()
            waitForMainQueue("platformTurnEnded")
            if marks.platformShowing == nil {
                marks.platformFrame(Vsync(at: CACurrentMediaTime(), interval: 1.0 / 60))
            }
            let shown = try XCTUnwrap(marks.platformShowing)
            // Advance past `shown` so `shown` and the reporting `applyNow` are clearly separated.
            waitFor("past shown") { CACurrentMediaTime() > shown + 0.03 }
        }

        func navValues(for route: String, since: Double) throws -> (ttr: Double, tti: Double) {
            let find: (String) -> Double? = { name in
                ExactJournal.shared.events.last {
                    $0.at >= since && $0.kind == "navigation"
                        && $0.fields["route"] as? String == route
                        && $0.fields["name"] as? String == name
                }?.fields["value"] as? Double
            }
            waitFor("TTI for \(route)") { find("tti") != nil }
            return (try XCTUnwrap(find("cold_ttr")), try XCTUnwrap(find("tti")))
        }

        // 1. Quiet cold back swipe reported inside `applyNow`: the reporting apply's
        //    own `workEnded` must not break `quiet`, so TTI equals `shown - start` (`cold_ttr`).
        let sinceQuiet = CACurrentMediaTime()
        try beginPlatformSwipe()
        session.applyNow(wireBatch([["op": "router", "top": 2, "pattern": "/back-quiet"]]))
        let quiet = try navValues(for: "/back-quiet", since: sinceQuiet)
        XCTAssertEqual(quiet.tti, quiet.ttr, accuracy: 1e-9,
                       "quiet cold back swipe must time TTI at `shown`, leaving out the reporting apply")

        // 2. Work ended between `shown` and the reporting `applyNow`: baseline at `shown`
        //    must see it, so TTI is timed at the ledger's time after the swipe, not `shown`.
        let sinceBetween = CACurrentMediaTime()
        try beginPlatformSwipe()
        session.workEnded()
        let afterWork = CACurrentMediaTime()
        waitFor("past workEnded") { CACurrentMediaTime() > afterWork + 0.01 }
        session.applyNow(wireBatch([["op": "router", "top": 3, "pattern": "/back-between"]]))
        let between = try navValues(for: "/back-between", since: sinceBetween)
        XCTAssertGreaterThan(between.tti, between.ttr + 0.02,
                             "work ending between `shown` and the reporting apply must not backdate TTI to `shown`")

        // 3. Work ends after the reporting `applyNow` while the async ledger read is in flight:
        //    `quiet` must be false so TTI is timed at the ledger's time, not `shown`.
        let sinceDuring = CACurrentMediaTime()
        try beginPlatformSwipe()
        let held = DispatchSemaphore(value: 0)
        var released = false
        defer { if !released { held.signal() } }
        Owner.shared.post { _ = held.wait(timeout: .now() + 30) }
        session.applyNow(wireBatch([["op": "router", "top": 4, "pattern": "/back-during-read"]]))
        session.workEnded()
        held.signal()
        released = true
        let during = try navValues(for: "/back-during-read", since: sinceDuring)
        XCTAssertGreaterThan(during.tti, during.ttr + 0.02,
                             "work ending while the ledger read is in flight must not backdate TTI to `shown`")
    }

    func testBakedCompatReadsWithoutPostingToOwner() throws {
        let jobsBefore = Owner.shared.jobsAsked
        let bytes = Runtime.bakedCompat()
        let json = try XCTUnwrap(try JSONSerialization.jsonObject(with: bytes) as? [String: Any])
        XCTAssertNotNil(json["id"])
        XCTAssertEqual(Owner.shared.jobsAsked, jobsBefore, "bakedCompat must read on the calling thread without using Owner.shared")
    }
}
