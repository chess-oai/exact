#if os(iOS) && !targetEnvironment(macCatalyst)
import ExactCore
import QuartzCore
import UIKit
import XCTest
@testable import ExactKit
@testable import ExactTraces

/// A recording on iOS 18 and later (`UpdateRecorder`): each UI update UIKit
/// makes, observed passively and timed by its phases, with the presentation
/// probe hearing when its frames reached the screen.
final class UpdateRecorderIOSTests: XCTestCase {
    override func setUp() { super.setUp(); sampleFramesFromBoot() }
    /// A recording keeps each UI update as a frame, timed by its phases,
    /// with the recorder's own time, presents its probe's drawables with
    /// them, and asks for no update or rate of its own; the simulator's
    /// Metal reports no presentation.
    func testARecordingKeepsEachUIUpdateTimedByItsPhases() throws {
        guard #available(iOS 18.0, *) else { throw XCTSkip("n/a: UIUpdateLink is iOS 18") }
        guard hostedWindowScene() != nil else { throw missing("scene", "a UI update link observes a window scene's updates") }
        let (session, window) = try windowed()
        defer { _ = session.sampler?.endRecording(); session.destroy(); window.isHidden = true }
        let sampler = try XCTUnwrap(session.sampler)
        XCTAssertTrue(sampler.beginRecording())
        let recorder = try XCTUnwrap(sampler.recorder as? UpdateRecorder, "a view in a window scene records its UI updates")
        XCTAssertFalse(recorder.link.requiresContinuousUpdates)
        XCTAssertEqual(recorder.link.preferredFrameRateRange, .default)
        let recording = try XCTUnwrap(sampler.recording)
        // The sampler's own display link, which a development build runs, makes updates of its own
        sampler.stop()
        let driver = updates(session.presenter.viewport)
        waitFor("six updates are kept and the probe has presented four drawables", facts: { recordingFacts(recorder) }) {
            recording.records.count >= 6 && (recorder.probe?.presentations ?? 0) >= 4
        }
        driver.isEnabled = false
        let period = 1000 / Double(window.screen.maximumFramesPerSecond)
        for r in recording.records.suffix(4) {
            let u = try XCTUnwrap(r.update)
            XCTAssertEqual(r.period, (period * 100).rounded() / 100)
            // A simulator's display may run slower than the fastest rate its device has
            let periods = (r.interval / period).rounded()
            XCTAssertEqual(r.interval, periods * period, accuracy: 0.5, "a whole number of periods")
            XCTAssertEqual(r.missed, Int(periods) - 1)
            XCTAssertGreaterThanOrEqual(u.work + 0.05, (r.commit ?? 0) + u.events + u.links, "its work holds its phases, each rounded to 0.01 ms")
            XCTAssertNotNil(r.main)
        }
        // Rounded to 0.01 ms, which a warm update's can be below
        XCTAssertGreaterThan(recording.records.compactMap(\.update?.own).max() ?? 0, 0)
        #if targetEnvironment(simulator)
        XCTAssertTrue(recording.records.allSatisfy { $0.probe == .pending || $0.probe == .noDrawable }, "the simulator's Metal reports nothing")
        #endif
    }

    /// In a production bake a passive recording starts no display link of
    /// the sampler's, whose callbacks would make UI updates of their own.
    func testAProductionBakesRecordingRunsNoDisplayLink() throws {
        guard #available(iOS 18.0, *) else { throw XCTSkip("n/a: UIUpdateLink is iOS 18") }
        guard hostedWindowScene() != nil else { throw missing("scene", "a UI update link observes a window scene's updates") }
        let measured = FrameSampler.measured
        FrameSampler.measured = false
        defer { FrameSampler.measured = measured }
        let (session, window) = try windowed()
        defer { _ = session.sampler?.endRecording(); session.destroy(); window.isHidden = true }
        session.sampler?.stop()
        session.sampler = FrameSampler(session: session)
        let sampler = try XCTUnwrap(session.sampler)
        XCTAssertTrue(sampler.beginRecording())
        XCTAssertNotNil(sampler.recorder)
        sampler.batch((1, 2), ms: 0.5)
        XCTAssertTrue(sampler.turnObservers.isEmpty, "a batch opens no segment")
    }

    /// Record Frames records through the developer menu's own path in a session the agent did not launch (LLP 1079
    /// D3): no sampler before it, a passive recording with the view in a window scene, a saved trace when it stops and
    /// no sampler after; an app's stop ends the menu's recording, which is the same one.
    func testRecordFramesRecordsPassivelySavesItsTraceAndLeavesNoSampler() throws {
        guard #available(iOS 18.0, *) else { throw XCTSkip("n/a: UIUpdateLink is iOS 18") }
        guard hostedWindowScene() != nil else { throw missing("scene", "a UI update link observes a window scene's updates") }
        FrameSampler.atBoot = false
        let command = TraceLink.command
        if command == nil { ExactTraces.install() }
        defer { TraceLink.command = command }
        let (session, window) = try windowed()
        defer { session.destroy(); window.isHidden = true }
        XCTAssertNil(session.sampler, "no sampler from boot")
        session.recordFrames(true)
        XCTAssertTrue(session.recordsFrames)
        let sampler = try XCTUnwrap(session.sampler)
        XCTAssertNotNil(sampler.recorder, "a passive recording")
        sampler.batch((1, 2), ms: 0.5)
        XCTAssertTrue(sampler.turnObservers.isEmpty, "a batch opens no display-link segment")
        // Save Trace meanwhile says where the frames are rather than showing the empty display-link ring as measured
        let snapshot = try session.saveTrace().get()
        defer { try? FileManager.default.removeItem(at: snapshot) }
        let trace = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(contentsOf: snapshot)) as? [String: Any])
        XCTAssertEqual((trace["frames"] as? [String: Any])?["unmeasured"] as? String, FrameSampler.ringlessReason)
        session.recordFrames(false)
        let url = try XCTUnwrap(session.lastRecordedTrace)
        defer { try? FileManager.default.removeItem(at: url) }
        XCTAssertTrue(FileManager.default.fileExists(atPath: url.path), "stopping saved the trace")
        let saved = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? [String: Any])
        XCTAssertEqual(saved["source"] as? String, "ui-updates", "the trace names what it read")
        XCTAssertNil(session.sampler, "the recording's sampler goes with it")
        session.recordFrames(true)
        _ = session.stopTrace()
        XCTAssertFalse(session.recordsFrames, "the app's stop ends the menu's recording")
        if let last = session.lastRecordedTrace { try? FileManager.default.removeItem(at: last) }
    }

    /// An update whose display-link callbacks run past its completion
    /// deadline commits late, and its frame's cause is its update's work.
    func testAnUpdatesWorkPastItsDeadlineIsItsCause() throws {
        guard #available(iOS 18.0, *) else { throw XCTSkip("n/a: UIUpdateLink is iOS 18") }
        guard hostedWindowScene() != nil else { throw missing("scene", "a UI update link observes a window scene's updates") }
        let (session, window) = try windowed()
        defer { _ = session.sampler?.endRecording(); session.destroy(); window.isHidden = true }
        let sampler = try XCTUnwrap(session.sampler)
        XCTAssertTrue(sampler.beginRecording())
        let recorder = try XCTUnwrap(sampler.recorder as? UpdateRecorder), recording = recorder.recording
        sampler.stop()
        let view = session.presenter.viewport
        var stall = false, stalled: (time: Double, firstRecord: Int)?
        let ticker = Ticker {
            guard stall, let info = UIUpdateInfo.current(for: view) else { return }
            stall = false
            Thread.sleep(forTimeInterval: max(0, info.completionDeadlineTime - CACurrentMediaTime()) + 0.012)
            let time = ((info.estimatedPresentationTime - ExactEnv.t0) * 1000 * 100).rounded() / 100
            stalled = (time, recording.records.count)
        }
        let link = CADisplayLink(target: ticker, selector: #selector(Ticker.tick))
        link.add(to: .main, forMode: .common)
        defer { link.invalidate() }
        waitFor("updates are kept", facts: { recordingFacts(recorder) }) { recording.records.count >= 4 }
        guard recording.records.count >= 4 else { return }
        // On a loaded box a stalled update can also begin later than it then works, or follow a gap longer than
        // its commit's delay, and the report then names that instead: stall until a frame is late by its work.
        var tried: [Int] = [], unkept = 0, matched: Int?
        stall = true
        waitFor("a stalled update whose late commit is its frame's largest delay, its start delay no longer than its work", facts: {
            "stall=\(stall) stalledAt=\(stalled.map { String($0.time) } ?? "none") unkept=\(unkept) " + recordingFacts(recorder)
                + " tried=" + tried.map { frameFacts(recording.records[$0]) }.joined(separator: " ")
        }) {
            if matched != nil { return true }
            guard let attempt = stalled,
                  let index = recording.records[attempt.firstRecord...].firstIndex(where: { $0.t >= attempt.time }) else { return false }
            stalled = nil
            let frame = recording.records[index]
            // A later record can be the first one kept if the recorder heard only part of the stalled update.
            if frame.t == attempt.time {
                tried.append(index)
                if let update = frame.update, update.start <= update.work,
                   FrameSampler.commitDelay(overrun: frame.overrun, period: frame.period) >= frame.interval - frame.period {
                    matched = index
                    return true
                }
            } else {
                unkept += 1
            }
            stall = true
            return false
        }
        stall = false
        for index in tried {
            let frame = recording.records[index]
            let facts = recordingFacts(recorder, at: index)
            XCTAssertGreaterThan(frame.overrun, 8, "the stalled update committed past its deadline: \(facts)")
            XCTAssertGreaterThan(frame.update?.links ?? 0, 10, "the callbacks ran long: \(facts)")
        }
        guard let index = matched else { return }
        XCTAssertEqual(lateEntry(at: index, of: recording)?["cause"] as? String, "update",
                       "the stalled update's work is its cause: \(recordingFacts(recorder, at: index))")
    }

    /// The motion series (LLP 1144 D8): a scroller the app moves in each
    /// update's display-link callbacks has a row for each update, holding the
    /// offset that update committed and its commit's outcome.
    func testTheMotionSeriesHoldsTheOffsetEachUpdateCommitted() throws {
        guard #available(iOS 18.0, *) else { throw XCTSkip("n/a: UIUpdateLink is iOS 18") }
        guard hostedWindowScene() != nil else { throw missing("scene", "a UI update link observes a window scene's updates") }
        let (session, window) = try windowed()
        defer { _ = session.sampler?.endRecording(); session.destroy(); window.isHidden = true }
        let sampler = try XCTUnwrap(session.sampler)
        XCTAssertTrue(sampler.beginRecording())
        let recorder = try XCTUnwrap(sampler.recorder as? UpdateRecorder), recording = recorder.recording
        sampler.stop()
        let view = session.presenter.viewport
        let scroll = UIScrollView(frame: view.bounds)
        scroll.contentSize = CGSize(width: view.bounds.width, height: view.bounds.height * 20)
        view.addSubview(scroll)
        defer { scroll.removeFromSuperview() }
        FrameSampler.scrolled(scroll, in: session, person: false)
        // Each update's offset, by when UIKit expects it on screen, as a recorded frame's `t` holds it
        var moved: [Double: Double] = [:]
        let ticker = Ticker {
            guard let info = UIUpdateInfo.current(for: view) else { return }
            scroll.contentOffset.y += 7
            // As a scroll view's delegate reports each offset, which keeps it the scroller the recording follows
            FrameSampler.scrolled(scroll, in: session, person: false)
            moved[((info.estimatedPresentationTime - ExactEnv.t0) * 1000 * 100).rounded() / 100] = scroll.contentOffset.y
        }
        let link = CADisplayLink(target: ticker, selector: #selector(Ticker.tick))
        link.add(to: .main, forMode: .common)
        defer { link.invalidate() }
        func rows() -> [[Any]] { (FrameSampler.report(recording, identity: [:])["motion"] as? [String: Any])?["rows"] as? [[Any]] ?? [] }
        func matched(_ rows: [[Any]]) -> [[Any]] { rows.filter { ($0[0] as? Double).flatMap { moved[$0] } != nil } }
        var checked = -1, matchedCount = 0
        waitFor("eight updates that moved the scroller are kept", facts: {
            "matched=\(matchedCount) moved=\(moved.count) " + recordingFacts(recorder)
        }) {
            let count = recording.records.count
            if count != checked {
                checked = count
                matchedCount = matched(rows()).count
            }
            return matchedCount >= 8
        }
        link.isPaused = true
        let motion = rows()
        let times = motion.compactMap { $0[0] as? Double }
        XCTAssertEqual(times, Array(Set(times)).sorted(), "one row an update, in order")
        for row in matched(motion) {
            XCTAssertEqual(row[2] as? Double, (row[0] as? Double).flatMap { moved[$0] }, "the offset its update committed")
            XCTAssertEqual(row[3] as? String, "moving")
            XCTAssertNotNil(row[4] as? Double, "its commit's overrun, judged by its deadline")
        }
    }

    /// A main thread busy between updates delays the next one: that frame
    /// is late, and its cause is the main thread.
    func testAMainThreadBusyBeforeAnUpdateIsItsCause() throws {
        guard #available(iOS 18.0, *) else { throw XCTSkip("n/a: UIUpdateLink is iOS 18") }
        guard hostedWindowScene() != nil else { throw missing("scene", "a UI update link observes a window scene's updates") }
        let (session, window) = try windowed()
        defer { _ = session.sampler?.endRecording(); session.destroy(); window.isHidden = true }
        let sampler = try XCTUnwrap(session.sampler)
        XCTAssertTrue(sampler.beginRecording())
        let recorder = try XCTUnwrap(sampler.recorder as? UpdateRecorder), recording = recorder.recording
        sampler.stop()
        let driver = updates(session.presenter.viewport)
        defer { driver.isEnabled = false }
        waitFor("updates are kept", facts: { recordingFacts(recorder) }) { recording.records.count >= 4 }
        guard recording.records.count >= 4 else { return }
        // Three of the intervals the updates come at, 50 ms at 60 Hz. A block under two can end before the second
        // frame time, and UIKit then runs the delayed update before its deadline with no frame missed; the third
        // lets the update after the block begin a period late.
        let period = 1000 / Double(window.screen.maximumFramesPerSecond)
        let blockMs = 3 * max(period, recording.records.suffix(4).map(\.interval).min() ?? period)
        // On a loaded box the frame after a block can be late for another reason too: the main thread slept
        // through part of its gap, or its commit or the one before it ended past its deadline. Block until the
        // main thread was busy through all but a period of a frame's gap and both commits were on time.
        var tried: [Int] = [], blocking = false, after: Int?, matched: Int?, waiting = true
        waitFor("a frame whose gap the main thread was busy through, its commits on time", facts: {
            "blockMs=\(blockMs) blocking=\(blocking) after=\(after.map { String($0) } ?? "none") " + recordingFacts(recorder)
                + " tried=" + tried.map { frameFacts(recording.records[$0]) }.joined(separator: " ")
        }) {
            if matched != nil { return true }
            if let n = after {
                guard recording.records.count > n else { return false }
                after = nil
                let frame = recording.records[n]
                tried.append(n)
                if frame.missed > 0 && !frame.quiet && frame.overrun == 0 && recording.records[n - 1].ownOverrun == 0
                    && (frame.main ?? 0) >= frame.interval - frame.period {
                    matched = n
                    return true
                }
                return false
            }
            if !blocking {
                blocking = true
                DispatchQueue.main.async {
                    guard waiting else { return }
                    Thread.sleep(forTimeInterval: blockMs / 1000)
                    (after, blocking) = (recording.records.count, false)
                }
            }
            return false
        }
        waiting = false
        for index in tried {
            let frame = recording.records[index]
            // Each term is rounded to 0.01 ms: judge a frame clear of the boundary
            if frame.missed > 0, (frame.main ?? 0) > frame.interval - frame.period + 0.05 {
                XCTAssertFalse(frame.quiet, "a gap the main thread was busy through is not quiet: \(recordingFacts(recorder, at: index))")
            }
        }
        guard let index = matched else { return }
        let facts = recordingFacts(recorder, at: index)
        XCTAssertGreaterThanOrEqual(recording.records[index].main ?? 0, blockMs, "the gap includes the block's main-thread time: \(facts)")
        XCTAssertEqual(lateEntry(at: index, of: recording)?["cause"] as? String, "main", "the main thread delayed the frame: \(facts)")
    }

    /// A gap in which nothing the recording follows moved and the main
    /// thread was idle owed no frame: quiet, and late only when its own
    /// commit ran past its deadline.
    func testAGapAtRestIsQuiet() throws {
        guard #available(iOS 18.0, *) else { throw XCTSkip("n/a: UIUpdateLink is iOS 18") }
        guard hostedWindowScene() != nil else { throw missing("scene", "a UI update link observes a window scene's updates") }
        let (session, window) = try windowed(plan: fixturePlan("STILL_PAGE"))
        defer { _ = session.sampler?.endRecording(); session.destroy(); window.isHidden = true }
        let sampler = try XCTUnwrap(session.sampler)
        XCTAssertTrue(sampler.beginRecording())
        let recorder = try XCTUnwrap(sampler.recorder as? UpdateRecorder), recording = recorder.recording
        sampler.stop()
        let view = try XCTUnwrap(window.rootViewController?.view)
        // The agent holds this session's sampler, so each batch, the boot's and this test's, opens the sampler's
        // display link for half a second, and UIKit updates at every frame while it runs. A still page sends none
        // of its own after boot; the linked app's (Caltrain sends one a second) would each open the link again.
        func atRest() -> Bool {
            sampler.turnObservers.isEmpty && session.frames.link == nil && !session.ownerInFlight && !session.activationInFlight
                && recorder.presented.map { CACurrentMediaTime() - $0 > 0.1 } == true
        }
        // A colour set at rest makes one update after a gap. On a loaded box the main thread can be busy through
        // that gap, or the update's commit can end past its deadline: set colours until a gap idled and committed
        // on time.
        var tried: [Int] = [], colours = 0, asked: (index: Int, from: Double)?, matched = false
        let colors = [UIColor.red, .blue, .green]
        waitFor("a gap at rest that the main thread idled through, committed on time", facts: {
            let age = recorder.presented.map { String(format: "%.3f", CACurrentMediaTime() - $0) } ?? "none"
            return "samplerLink=\(!sampler.turnObservers.isEmpty) sessionLink=\(session.frames.link != nil) "
                + "ownerInFlight=\(session.ownerInFlight) activationInFlight=\(session.activationInFlight) "
                + "presentationAgeSeconds=\(age) " + recordingFacts(recorder)
                + " tried=" + tried.map { frameFacts(recording.records[$0]) }.joined(separator: " ")
        }) {
            if matched { return true }
            if let (n, from) = asked {
                guard recording.records.count > n else { return false }
                asked = nil
                let gap = recording.records[n]
                // The colour's frame is the one whose gap began at the baseline the colour was set on: an update
                // the recorder heard only part of takes the batch, moves the baseline and keeps no frame
                guard abs(gap.t - gap.interval - from) < 0.5 else { return false }
                tried.append(n)
                matched = gap.quiet && gap.overrun == 0
                return matched
            }
            guard atRest(), let presented = recorder.presented else { return false }
            asked = (recording.records.count, (presented - ExactEnv.t0) * 1000)
            sampler.batch((1, 1), ms: 0.1)
            view.backgroundColor = colors[colours % colors.count]
            colours += 1
            return false
        }
        for index in tried {
            let gap = recording.records[index], facts = recordingFacts(recorder, at: index)
            XCTAssertGreaterThan(gap.missed, 0, "the update after rest ends a gap: \(facts)")
            XCTAssertEqual(gap.batches, 1, "the gap's frame holds the batch: \(facts)")
            // Main-thread idle time beyond one period of the gap, in ms. Each term is rounded to 0.01 ms.
            let idle = gap.interval - gap.period - (gap.main ?? 0)
            if abs(idle) > 0.05 {
                XCTAssertEqual(gap.quiet, idle > 0, "a gap at rest is quiet exactly when the main thread idled for over a period of it: \(facts)")
            }
            XCTAssertEqual(lateEntry(at: index, of: recording) != nil, !gap.quiet || gap.overrun > 0,
                           "a quiet gap is late only by its commit: \(facts)")
        }
    }

    func testAFirstBatchOrScrollAfterRestDoesNotOweTheIdleGap() throws {
        guard #available(iOS 18.0, *) else { throw XCTSkip("UIUpdateLink requires iOS 18") }
        let period = 1000.0 / 120
        XCTAssertTrue(UpdateRecorder.quietGap(previous: 10, expected: 11, period: period, main: 2,
                                              batchAt: 10.99, continuingScroll: false), "a reply after rest starts work when it arrives")
        XCTAssertTrue(UpdateRecorder.quietGap(previous: 10, expected: 11, period: period, main: 2,
                                              batchAt: nil, continuingScroll: false), "a newly followed scroll owes no earlier frame")
        XCTAssertFalse(UpdateRecorder.quietGap(previous: 10, expected: 11, period: period, main: 995,
                                               batchAt: 10.99, continuingScroll: false), "a busy main thread delayed an update")
        XCTAssertFalse(UpdateRecorder.quietGap(previous: 10, expected: 11, period: period, main: 2,
                                               batchAt: 10.001, continuingScroll: false), "work pending throughout the gap was owed")
        XCTAssertFalse(UpdateRecorder.quietGap(previous: 10, expected: 11, period: period, main: 2,
                                               batchAt: nil, continuingScroll: true), "an ongoing glide still owes its frames")
    }

    func testInactivityAndWindowRemovalResetTheRecordingBaselineAndProbe() throws {
        guard #available(iOS 18.0, *) else { throw XCTSkip("UIUpdateLink requires iOS 18") }
        guard hostedWindowScene() != nil else { throw missing("scene", "recording lifecycle follows its window") }
        let (session, window) = try windowed()
        defer { _ = session.sampler?.endRecording(); session.destroy(); window.isHidden = true }
        let sampler = try XCTUnwrap(session.sampler)
        XCTAssertTrue(sampler.beginRecording())
        sampler.stop()
        let recorder = try XCTUnwrap(sampler.recorder as? UpdateRecorder)
        let view = session.presenter.viewport
        let driver = updates(view)
        defer { driver.isEnabled = false }
        waitFor("the recorder has a timing baseline and probe", facts: { recordingFacts(recorder) }) {
            recorder.presented != nil && recorder.probe != nil
        }
        let center = NotificationCenter.default
        center.post(name: UIApplication.willResignActiveNotification, object: nil)
        XCTAssertFalse(recorder.link.isEnabled)
        XCTAssertNil(recorder.presented)
        XCTAssertNil(recorder.probe)
        sampler.batch((10, 10), ms: 0.1)
        center.post(name: UIApplication.didBecomeActiveNotification, object: nil)
        XCTAssertTrue(recorder.link.isEnabled)
        XCTAssertNil(recorder.presented, "the first foreground update establishes a new baseline")
        waitFor("the resumed recording has a baseline and probe", facts: { recordingFacts(recorder) }) {
            recorder.presented != nil && recorder.probe != nil
        }
        view.removeFromSuperview()
        XCTAssertFalse(recorder.link.isEnabled)
        XCTAssertNil(recorder.presented)
        XCTAssertNil(recorder.probe)
        try XCTUnwrap(window.rootViewController?.view).addSubview(view)
        XCTAssertTrue(recorder.link.isEnabled)
        XCTAssertNil(recorder.presented, "a new window establishes its own baseline")
    }

    /// The probe's reports reach the frames whose updates presented their
    /// drawables, in whatever order they come: on time, late or never shown.
    /// On the simulator, whose Metal reports nothing, the test stands in for it.
    func testTheProbesReportsReachTheFramesThatPresentedTheirDrawables() throws {
        guard #available(iOS 18.0, *) else { throw XCTSkip("n/a: UIUpdateLink is iOS 18") }
        guard hostedWindowScene() != nil else { throw missing("scene", "the presentation probe presents in a window scene's window") }
        #if !targetEnvironment(simulator)
        throw XCTSkip("n/a: a device's Metal reports for itself")
        #else
        let (session, window) = try windowed()
        defer { _ = session.sampler?.endRecording(); session.destroy(); window.isHidden = true }
        let sampler = try XCTUnwrap(session.sampler)
        XCTAssertTrue(sampler.beginRecording())
        let recorder = try XCTUnwrap(sampler.recorder as? UpdateRecorder), recording = recorder.recording
        sampler.stop()
        let driver = updates(session.presenter.viewport)
        defer { driver.isEnabled = false }
        waitFor("frames wait for their drawables' reports", facts: { recordingFacts(recorder) }) { recording.awaiting.count >= 3 }
        guard recording.awaiting.count >= 3 else { return }
        let probe = try XCTUnwrap(recorder.probe)
        let waits = recording.awaiting.sorted { $0.key < $1.key }.prefix(3).map { (number: $0.key, frame: $0.value.frame, expected: $0.value.expected) }
        let period = recording.records[waits[1].frame].period
        probe.heard(waits[2].number, at: 0)
        probe.heard(waits[1].number, at: waits[1].expected + 2 * period / 1000)
        probe.heard(waits[0].number, at: waits[0].expected)
        let frames = waits.map(\.frame)
        waitFor("the next update takes the reports in", facts: {
            let drawables = waits.map { "\($0.number):\(recording.records[$0.frame].probe?.rawValue ?? "none")" }
            return "drawableProbes=\(drawables) " + recordingFacts(recorder)
        }) {
            frames.allSatisfy { recording.records[$0].probe != .pending }
        }
        XCTAssertNil(recording.records[frames[0]].screenLate)
        XCTAssertEqual(try XCTUnwrap(recording.records[frames[1]].screenLate), 2 * period, accuracy: 0.01)
        XCTAssertEqual(frames.map { recording.records[$0].probe }, [.presented, .presented, .zero])
        XCTAssertEqual(recording.records.filter { $0.probe == .presented || $0.probe == .zero }.count, 3, "and no other frame")
        #endif
    }

    /// A recording whose view moves into another window takes its probe
    /// there at its next update; the waits for the first probe's drawables go.
    func testTheProbeFollowsItsViewIntoAnotherWindow() throws {
        guard #available(iOS 18.0, *) else { throw XCTSkip("n/a: UIUpdateLink is iOS 18") }
        guard let scene = hostedWindowScene() else { throw missing("scene", "the presentation probe presents in a window scene's window") }
        let (session, window) = try windowed()
        let other = UIWindow(windowScene: scene)
        other.frame = window.frame
        other.rootViewController = UIViewController()
        other.makeKeyAndVisible()
        defer { _ = session.sampler?.endRecording(); session.destroy(); window.isHidden = true; other.isHidden = true }
        let sampler = try XCTUnwrap(session.sampler)
        XCTAssertTrue(sampler.beginRecording())
        let recorder = try XCTUnwrap(sampler.recorder as? UpdateRecorder)
        sampler.stop()
        let driver = updates(session.presenter.viewport)
        defer { driver.isEnabled = false }
        waitFor("the probe presents", facts: { recordingFacts(recorder) }) { (recorder.probe?.presentations ?? 0) >= 2 }
        let first = try XCTUnwrap(recorder.probe)
        recorder.recording.awaiting[Int.max] = (0, 0)
        other.rootViewController?.view.addSubview(session.presenter.viewport)
        waitFor("the probe is in the view's new window", facts: {
            "firstProbe=\(recorder.probe === first) inOtherWindow=\(recorder.probe?.isIn(other) == true) " + recordingFacts(recorder)
        }) {
            recorder.probe.map { $0 !== first && $0.isIn(other) } ?? false
        }
        XCTAssertFalse(first.isInstalled, "and gone from the old one")
        XCTAssertNil(recorder.recording.awaiting[Int.max], "with the waits for its drawables")
    }

    /// The recorder and its probe go with the recording's end, and with its
    /// session, but not when the sampler stops on its own.
    func testTheRecorderGoesWithItsRecordingAndItsSession() throws {
        guard #available(iOS 18.0, *) else { throw XCTSkip("n/a: UIUpdateLink is iOS 18") }
        guard hostedWindowScene() != nil else { throw missing("scene", "a UI update link observes a window scene's updates") }
        let (session, window) = try windowed()
        defer { session.destroy(); window.isHidden = true }
        let sampler = try XCTUnwrap(session.sampler)
        let driver = updates(session.presenter.viewport)
        defer { driver.isEnabled = false }
        XCTAssertTrue(sampler.beginRecording())
        let first = try XCTUnwrap(sampler.recorder as? UpdateRecorder)
        waitFor("the probe is in its window", facts: { recordingFacts(first) }) { first.probe?.isInstalled == true }
        sampler.stop()
        XCTAssertTrue(first.probe?.isInstalled == true, "a quiet stop leaves the recording running")
        let probe = try XCTUnwrap(first.probe)
        XCTAssertNotNil(sampler.endRecording())
        XCTAssertNil(sampler.recorder)
        XCTAssertFalse(probe.isInstalled, "the recording's end removes its probe")
        XCTAssertTrue(sampler.beginRecording())
        let second = try XCTUnwrap(sampler.recorder as? UpdateRecorder)
        waitFor("the second probe is in its window", facts: { recordingFacts(second) }) { second.probe?.isInstalled == true }
        let secondProbe = try XCTUnwrap(second.probe)
        session.destroy()
        XCTAssertFalse(secondProbe.isInstalled, "a destroyed session's recorder stops")
    }

    /// The render inventory names what costs the render server a pass of
    /// its own, in the scroll-feel recorder's vocabulary (LLP 1144 D6): a
    /// material and a shadow without a path in a scroller's content, placed
    /// at their content offsets wherever they lie, a material outside it in
    /// the window's; its counts and pixels only for what the window shows. A
    /// hidden layer and a layer masked by an empty mask are not mounted, and
    /// a material's own layers count only as the material.
    func testTheRenderInventoryNamesWhatCostsTheRenderServer() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "the inventory reads a window's layers") }
        let window = UIWindow(windowScene: scene)
        window.frame = CGRect(x: 0, y: 0, width: 390, height: 844)
        window.rootViewController = UIViewController()
        window.makeKeyAndVisible()
        defer { window.isHidden = true }
        let root = try XCTUnwrap(window.rootViewController?.view)
        let scroll = UIScrollView(frame: root.bounds)
        scroll.contentSize = CGSize(width: 390, height: 3000)
        root.addSubview(scroll)
        scroll.contentOffset.y = 500
        window.layoutIfNeeded()
        // On an iPhone 18 Pro simulator, whose window has a top safe area inset, UIKit gives the
        // scroller a scroll edge effect (UIScrollEdgeEffect, iOS 26) with two backdrop layers of its
        // own; on an iPhone Duo's, which has no such inset, it gives none. The inventory counts
        // them, so the materials' backdrop layers are what the later read adds to this one.
        func backdrops(_ inventory: [String: Any]) throws -> [Double] {
            try XCTUnwrap((inventory["private"] as? [String: Any])?["backdrop"] as? [Double], "a development build tells a backdrop layer")
        }
        let bare = FrameSampler.renderInventory(in: window, scroller: scroll)
        let scrollerBackdrops = try backdrops(bare)
        let scrollerFilters = try XCTUnwrap((bare["features"] as? [String: [Double]])?["filter"])
        let blur = UIVisualEffectView(effect: UIBlurEffect(style: .systemMaterial))
        blur.frame = CGRect(x: 0, y: 1200, width: 390, height: 80)
        scroll.addSubview(blur)
        func box(_ frame: CGRect, in parent: UIView, _ change: (UIView) -> Void = { _ in }) -> UIView {
            let view = UIView(frame: frame)
            change(view)
            parent.addSubview(view)
            return view
        }
        // A shadow above the port, one in it, and a hidden one
        _ = box(CGRect(x: 20, y: 400, width: 350, height: 100), in: scroll) { $0.layer.shadowOpacity = 0.2 }
        _ = box(CGRect(x: 20, y: 900, width: 350, height: 100), in: scroll) { $0.layer.shadowOpacity = 0.2 }
        _ = box(CGRect(x: 20, y: 600, width: 350, height: 100), in: scroll) { $0.layer.shadowOpacity = 0.2; $0.isHidden = true }
        // A group's opacity and a rounded clip over sublayers, and a masked-out shadow
        let group = box(CGRect(x: 20, y: 1000, width: 100, height: 50), in: scroll) { $0.alpha = 0.5 }
        _ = box(CGRect(x: 0, y: 0, width: 10, height: 10), in: group)
        let corner = box(CGRect(x: 200, y: 1000, width: 100, height: 50), in: scroll) { $0.layer.cornerRadius = 8; $0.clipsToBounds = true }
        _ = box(CGRect(x: 0, y: 0, width: 10, height: 10), in: corner)
        _ = box(CGRect(x: 20, y: 1060, width: 100, height: 50), in: scroll) { $0.layer.shadowOpacity = 0.2; $0.layer.mask = CALayer() }
        let bar = UIVisualEffectView(effect: UIBlurEffect(style: .systemMaterial))
        bar.frame = CGRect(x: 0, y: 760, width: 390, height: 84)
        root.addSubview(bar)
        window.layoutIfNeeded()
        let inventory = FrameSampler.renderInventory(in: window, scroller: scroll)
        let rows = try XCTUnwrap(inventory["rows"] as? [[Any]])
        func row(_ kind: String, _ place: String) -> [Any]? { rows.first { $0[0] as? String == kind && $0[1] as? String == place } }
        let material = try XCTUnwrap(row("material", "content"))
        XCTAssertEqual((material[3] as? Double ?? 0) + (material[4] as? Double ?? 0), 1280, "the scrolled material at its content offset")
        XCTAssertEqual(try XCTUnwrap(row("material", "fixed"))[3] as? Double, 760, "the bar's material in the window")
        let shadowRows = rows.filter { $0[0] as? String == "shadow" }
        XCTAssertEqual(shadowRows.count, 1, "one row of the shown shadows: not the hidden one, nor the one an empty mask hides")
        XCTAssertEqual(shadowRows.first?[3] as? Double, 400, "the row reaches above the port")
        XCTAssertEqual(shadowRows.first?[5] as? Int, 2)
        XCTAssertNotNil(row("backdrop", "fixed"), "a development build names the material's backdrop layer")
        XCTAssertFalse(rows.contains { $0[0] as? String == "filter" && $0[1] as? String == "fixed" && (($0[3] as? Double ?? 0) >= 700) },
                       "the bar material's own layers count only as the material")
        let scale = Double(window.traitCollection.displayScale)
        let features = try XCTUnwrap(inventory["features"] as? [String: [Double]])
        XCTAssertEqual(features["filter"], scrollerFilters, "the materials add no filter feature over the scroller's own")
        XCTAssertEqual(features["shadow"], [1, (350 * 100 * scale * scale).rounded()], "only the shadow the port shows counts")
        XCTAssertEqual(features["group"]?.first, 1)
        XCTAssertEqual(features["corner"]?.first, 1)
        let materialPixels = ((390 * 80 + 390 * 84) * scale * scale).rounded()
        XCTAssertEqual(features["material"], [2, materialPixels], "the two materials, each once")
        XCTAssertEqual(zip(try backdrops(inventory), scrollerBackdrops).map { $0 - $1 }, [2, materialPixels], "each material's backdrop layer, over the scroller's own")
        let mounted = try XCTUnwrap(inventory["mounted"] as? Int), layers = try XCTUnwrap(inventory["layers"] as? Int)
        XCTAssertGreaterThan(mounted, layers, "the shadow above the port is mounted and shows nothing")
        XCTAssertGreaterThan(layers, 5)
        XCTAssertGreaterThan(inventory["bounds"] as? Double ?? 0, 390 * 844 * scale * scale, "the window's own layers fill it")
        // A kind on more than four nodes in one place is one row of their span and count; four keep theirs
        let masks = (0..<6).map { FrameSampler.RenderRow(kind: "mask", place: "content", node: "text-\($0)", top: 1500 + Double($0) * 40, bottom: 1520 + Double($0) * 40, count: 1) }
        let shadows = (0..<4).map { FrameSampler.RenderRow(kind: "shadow", place: "content", node: "card-\($0)", top: Double($0) * 100, bottom: Double($0) * 100 + 80, count: 2) }
        let rowsOut = FrameSampler.collapsed(masks + shadows)
        XCTAssertEqual(rowsOut.filter { $0.kind == "shadow" }.count, 4)
        let mask = try XCTUnwrap(rowsOut.first { $0.kind == "mask" })
        XCTAssertEqual(rowsOut.filter { $0.kind == "mask" }.count, 1)
        XCTAssertEqual(mask.node, "6 nodes")
        XCTAssertEqual(mask.top, 1500)
        XCTAssertEqual(mask.bottom, 1720)
        XCTAssertEqual(mask.count, 6)
        XCTAssertEqual(rowsOut.map(\.top), rowsOut.map(\.top).sorted(), "down the scroller")
        let fixed = FrameSampler.RenderRow(kind: "backdrop", place: "fixed", node: "", top: 760, bottom: 844, count: 1)
        XCTAssertEqual(FrameSampler.collapsed(shadows + [fixed]).first?.place, "fixed", "what every frame shows first")
    }

    /// UIKit's scroll edge effect layers stay pinned to the scroller's port, so the inventory rows them as `fixed`
    /// in window coordinates rather than as `content` at the scroll offset, never merging with scrolled materials.
    func testScrollEdgeEffectLayersRowAsFixedNotContent() throws {
        guard #available(iOS 26.0, *) else { throw XCTSkip("scroll edge effects require iOS 26") }
        guard let scene = hostedWindowScene() else { throw missing("scene", "the inventory reads a window's layers") }
        for useExactScroll in [false, true] {
            let vc = UIViewController()
            vc.title = "Feed"
            let nav = UINavigationController(rootViewController: vc)
            let window = UIWindow(windowScene: scene)
            window.frame = scene.coordinateSpace.bounds
            window.rootViewController = nav
            window.makeKeyAndVisible()
            defer { window.isHidden = true }
            let scroll: UIScrollView
            let holder: UIView
            if useExactScroll {
                let exact = ScrollView(frame: vc.view.bounds)
                exact.holdChildren()
                scroll = exact
                holder = try XCTUnwrap(exact.content)
            } else {
                scroll = UIScrollView(frame: vc.view.bounds)
                holder = scroll
            }
            scroll.autoresizingMask = [.flexibleWidth, .flexibleHeight]
            scroll.contentSize = CGSize(width: vc.view.bounds.width, height: 3000)
            if useExactScroll { holder.frame = CGRect(origin: .zero, size: scroll.contentSize) }
            let blur = UIVisualEffectView(effect: UIBlurEffect(style: .systemMaterial))
            blur.frame = CGRect(x: 0, y: 1200, width: vc.view.bounds.width, height: 80)
            holder.addSubview(blur)
            vc.view.addSubview(scroll)
            vc.setContentScrollView(scroll, for: .top)
            window.layoutIfNeeded()
            scroll.contentOffset.y = 500
            scroll.layoutIfNeeded()
            RunLoop.main.run(until: Date().addingTimeInterval(0.05))
            let inventory = FrameSampler.renderInventory(in: window, scroller: scroll)
            let rows = try XCTUnwrap(inventory["rows"] as? [[Any]])
            let contentBackdrops = rows.filter { $0[0] as? String == "backdrop" && $0[1] as? String == "content" }
            XCTAssertEqual(contentBackdrops.count, 1, "only the scrolled material's backdrop rows as content: \(rows)")
            XCTAssertEqual(try XCTUnwrap(contentBackdrops.first?[3] as? Double), 1200, accuracy: 0.5,
                           "the scrolled backdrop stays at its content offset without merging with the edge effect: \(rows)")
            XCTAssertEqual(contentBackdrops.first?[5] as? Int, 1, "one scrolled backdrop: \(rows)")
            let fixedBackdrops = rows.filter { $0[0] as? String == "backdrop" && $0[1] as? String == "fixed" }
            XCTAssertFalse(fixedBackdrops.isEmpty, "the scroll edge effect's backdrops row as fixed: \(rows)")
            XCTAssertEqual(try XCTUnwrap(fixedBackdrops.first?[3] as? Double), 0, accuracy: 1,
                           "the edge effect's fixed backdrop sits at the top of the window, not at offset 500: \(rows)")
            XCTAssertTrue(rows.filter { $0[0] as? String == "filter" && $0[1] as? String == "content" }.isEmpty,
                          "the scroll edge effect's filter does not row as content: \(rows)")
        }
    }

    /// A session's viewport in a window of the hosted scene, and the window.
    private func windowed(plan: Data? = nil) throws -> (ExactSession, UIWindow) {
        let window = UIWindow(windowScene: try XCTUnwrap(hostedWindowScene()))
        let size = CGSize(width: 390, height: 844)
        window.frame = CGRect(origin: .zero, size: size)
        window.rootViewController = UIViewController()
        window.makeKeyAndVisible()
        let session = ExactApp.shared.makeSession()
        let boot = plan.map { session.boot(plan: $0, size: size) } ?? session.boot(size: size)
        XCTAssertNil(boot.error)
        session.presenter.viewport.frame = window.bounds
        window.rootViewController?.view.addSubview(session.presenter.viewport)
        return (session, window)
    }

    /// A link of the test's own that asks for an update every frame.
    @available(iOS 18.0, *)
    private func updates(_ view: UIView) -> UIUpdateLink {
        let link = UIUpdateLink(view: view)
        link.addAction(to: .afterUpdateComplete) { _, _ in }
        link.requiresContinuousUpdates = true
        link.isEnabled = true
        return link
    }

    /// The report's late entry for the frame at `index`, from a report of that frame and the one before it,
    /// whose late commit its hitch counts against: a whole recording's report keeps only its largest hitches.
    private func lateEntry(at index: Int, of recording: FrameSampler.Recording) -> [String: Any]? {
        let pair = FrameSampler.Recording()
        pair.records = Array(recording.records[max(0, index - 1)...index])
        pair.scrollers = recording.scrollers
        let late = FrameSampler.report(pair, identity: [:])["late"] as? [[String: Any]] ?? []
        // The entries are in the recording's order, and two updates can share a frame time: the frame's is the last
        return late.last { $0["t"] as? Double == recording.records[index].t }
    }

    private func frameFacts(_ record: FrameSampler.Record) -> String {
        let main = record.main.map { String($0) } ?? "none"
        let update = record.update.map { " start=\($0.start) links=\($0.links) work=\($0.work)" } ?? ""
        return "[t=\(record.t) interval=\(record.interval) period=\(record.period) missed=\(record.missed) main=\(main) "
            + "overrun=\(record.overrun) ownOverrun=\(record.ownOverrun) quiet=\(record.quiet) batches=\(record.batches)\(update)]"
    }

    /// The recording's state and the last three frames, or the frame at `index` and the one before it.
    @available(iOS 18.0, *)
    private func recordingFacts(_ recorder: UpdateRecorder, at index: Int? = nil) -> String {
        let records = recorder.recording.records
        let recent = index.map { records[max(0, $0 - 1)...$0] } ?? records.suffix(3)
        return "enabled=\(recorder.link.isEnabled) baseline=\(recorder.presented != nil) probe=\(recorder.probe != nil) "
            + "presentations=\(recorder.probe?.presentations ?? 0) appState=\(UIApplication.shared.applicationState.rawValue) "
            + "records=\(records.count) awaiting=\(recorder.recording.awaiting.count) " + recent.map(frameFacts).joined(separator: " ")
    }
}

/// A display link's target that runs a closure at each callback.
private final class Ticker: NSObject {
    let body: () -> Void
    init(_ body: @escaping () -> Void) { self.body = body }
    @objc func tick() { body() }
}
#endif
