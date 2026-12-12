#if os(macOS)
import AppKit
import XCTest
import QuartzCore
@testable import ExactKit
@testable import ExactFrameHealth

final class FrameHealthMacTests: XCTestCase {
    func testClearKeepsPauseAndTheRequestedRateAndDiscardsRetainedHitches() throws {
        _ = NSApplication.shared
        let health = FrameHealth(enabled: true)
        defer { health.destroy() }
        let overlay = FrameHealthOverlayMac(health: health)
        overlay.frame = CGRect(x: 0, y: 0, width: 640, height: 480)
        overlay.setVisible(true)
        overlay.layoutSubtreeIfNeeded()
        health.requestedRate(120)
        let start = CACurrentMediaTime()
        health.record(arrival: start, target: start + 0.001, period: 1 / 120, finished: start + 0.010)
        XCTAssertGreaterThan(health.historyStatus().retained, 0)
        overlay.card.activate?(.status)
        overlay.card.activate?(.details)
        let elements = overlay.card.accessibilityChildren()?.compactMap { $0 as? NSAccessibilityElement } ?? []
        let clear = try XCTUnwrap(elements.first { $0.accessibilityLabel() == "Clear frame health" })
        let generation = health.snapshot().generation
        XCTAssertTrue(clear.accessibilityPerformPress())
        XCTAssertGreaterThan(health.snapshot().generation, generation)
        XCTAssertEqual(health.snapshot().callbacks, 0)
        XCTAssertEqual(health.historyStatus().retained, 0)
        XCTAssertEqual(health.requestedHertz, 120)
        XCTAssertEqual(health.requestedPeriodNs, 8_333_333)
        XCTAssertEqual(overlay.card.state.status, .paused)
        XCTAssertEqual(overlay.card.state.rows[0].1, "—")
        XCTAssertTrue(overlay.card.state.showsDetails)
        XCTAssertTrue(overlay.card.chart.held)
        overlay.card.activate?(.status)
        XCTAssertFalse(overlay.card.chart.held)
        XCTAssertTrue(clear.accessibilityPerformPress())
        XCTAssertNotEqual(overlay.card.state.status, .paused)
        overlay.setVisible(false)
    }

    func testPlatformTrackpadReplayIsRefusedBeforeInputOrClockChanges() throws {
        guard !ExactEnv.agentFreezes else { throw XCTSkip("platform-timing input regression") }
        _ = NSApplication.shared
        let session = ExactApp.shared.makeSession(label: "platform-trackpad-replay")
        defer { session.destroy() }
        session.clock = nil
        let health = session.health
        _ = health.setAgentCapture("start")
        let before = session.presenter.agentPointer
        let reply = session.agentInstance.tap(["id": 1, "wheel": [0.0, 100.0], "gesture": true])
        XCTAssertEqual(reply["code"] as? String, "platform-trackpad-replay-unqualified")
        XCTAssertNil(session.clock)
        XCTAssertEqual(session.presenter.agentPointer, before)
        XCTAssertTrue(health.liveCapture)
    }
    func testDesktopPressPolicyFollowsSixtyOneTwentyAndHigherRefreshDisplays() {
        for maximum in [60, 120, 240, 360] {
            let range = PressClock.rate(maximum: maximum)
            XCTAssertEqual(range.maximum, Float(maximum))
            XCTAssertEqual(range.preferred, Float(maximum))
            XCTAssertLessThanOrEqual(range.minimum, range.maximum)
            XCTAssertEqual(Frames.requestedRange(maximum: maximum, full: true, paint: false).preferred, Float(maximum))
            XCTAssertLessThanOrEqual(Frames.requestedRange(maximum: maximum, full: false, paint: true).maximum, 60)
        }
    }
    func testClosingThePressWindowClearsAnUnfinishedPress() {
        _ = NSApplication.shared
        let presenter = Presenter()
        let window = NSWindow(contentRect: CGRect(x: 0, y: 0, width: 320, height: 240), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = presenter.viewport
        let node = NodeView(id: 1, kind: "view", presenter: presenter)
        presenter.root.addSubview(node)
        node.press.aim(0.94, at: CACurrentMediaTime())
        PressClock.shared.run(node)
        window.close()
        XCTAssertEqual(node.press.to, 1)
    }
    func testDesktopCardKeepsItsPositionAlongEveryEdgeAfterLayout() {
        _ = NSApplication.shared
        let health = FrameHealth(enabled: true)
        defer { health.destroy() }
        let overlay = FrameHealthOverlayMac(health: health)
        overlay.frame = CGRect(x: 0, y: 0, width: 900, height: 900)
        overlay.setVisible(true)
        overlay.layoutSubtreeIfNeeded()
        let right = overlay.bounds.maxX - 8 - overlay.card.frame.width
        let top = overlay.bounds.maxY - 8 - overlay.card.frame.height
        let x = 8 + (right - 8) * 0.37
        for target in [CGPoint(x: 8, y: 150), CGPoint(x: right, y: 180), CGPoint(x: 160, y: 8), CGPoint(x: x, y: top)] {
            overlay.card.grabbed?()
            overlay.card.moved?(target)
            overlay.card.released?(.zero)
            XCTAssertEqual(overlay.card.frame.minX, target.x, accuracy: 0.001)
            XCTAssertEqual(overlay.card.frame.minY, target.y, accuracy: 0.001)
        }
        overlay.card.layer?.removeAllAnimations()
        overlay.setVisible(false)
        overlay.setVisible(true)
        overlay.needsLayout = true
        overlay.layoutSubtreeIfNeeded()
        XCTAssertEqual(overlay.card.frame.minX, x, accuracy: 0.001)
        overlay.frame.size.width = 1200
        overlay.layout()
        XCTAssertEqual(overlay.card.frame.minX, 8 + (overlay.bounds.width - 16 - overlay.card.frame.width) * 0.37, accuracy: 0.001)
        XCTAssertEqual(overlay.card.frame.maxY, overlay.bounds.maxY - 8, accuracy: 0.001)
        overlay.setVisible(false)
    }

    /// Share gives one text, the summary and then the agent report, and its picker offers Copy first: AppKit's picker
    /// offers no Copy for text
    func testShareGivesTheSummaryThenTheAgentReportAndOffersCopy() throws {
        _ = NSApplication.shared
        let health = FrameHealth(enabled: true)
        defer { health.destroy() }
        let overlay = FrameHealthOverlayMac(health: health)
        var shared: String?
        overlay.shareText { shared = $0 }
        waitFor("the report is encoded") { shared != nil }
        let text = try XCTUnwrap(shared)
        XCTAssertTrue(text.hasPrefix("# Frame health, idle\n\nA summary of how smoothly this app is drawing, followed by detailed data for an AI agent.\n\n"
            + "## What was measured\n\n- Frames: the frames Exact drew\n"), "the card's status, then the summary: \(text)")
        let parts = text.components(separatedBy: "\n\n### Exact's frames (`\(health.source)`)\n\n")
        XCTAssertEqual(parts.count, 2, text)
        XCTAssertTrue(parts[0].hasSuffix("\n\n## Data for an AI agent\n\nThere is one report, because on the Mac and on iOS before 18 "
            + "the card can't measure all screen updates. The JSON format is described in Exact's docs/contract-for-agents.md "
            + "(search for exact.frame-health/2)."), text)
        let json = try XCTUnwrap(parts[1].components(separatedBy: "```json\n").last?.components(separatedBy: "\n```").first)
        let report = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(json.utf8)) as? [String: Any])
        XCTAssertEqual(report["format"] as? String, FrameHealthReport.format)
        XCTAssertEqual(report["source"] as? String, health.source)
        let pasteboard = NSPasteboard(name: .init("exact-test-\(UUID().uuidString)"))
        defer { pasteboard.releaseGlobally() }
        overlay.pasteboard = pasteboard
        let copy = try XCTUnwrap(overlay.sharingServicePicker(NSSharingServicePicker(items: [text]), sharingServicesForItems: [text],
            proposedSharingServices: []).first)
        XCTAssertEqual(copy.title, "Copy")
        copy.perform(withItems: [text])
        waitFor("Copy writes the text") { pasteboard.string(forType: .string) == text }
    }

    func testDesktopCardUsesHostSlotTakesClicksWithinItsBoundsAndClampsWithoutResizingTheApp() throws {
        _ = NSApplication.shared
        let session = ExactApp.shared.makeSession(label: "desktop-frame-health")
        let window = NSWindow(contentRect: CGRect(x: 0, y: 0, width: 640, height: 480), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        let host = NSView(frame: CGRect(x: 0, y: 0, width: 640, height: 480)), exact = ExactView(session: session)
        window.contentView = host
        exact.frame = host.bounds; host.addSubview(exact)
        defer { window.close(); session.destroy() }
        session.frameHealthContainer = host
        let before = exact.frame
        exact.toggleFrameHealth(nil)
        let overlay = try XCTUnwrap(session.health.desktopOverlay)
        overlay.layoutSubtreeIfNeeded()
        XCTAssertEqual(exact.frame, before)
        XCTAssertTrue(session.health.hudVisible)
        XCTAssertEqual(overlay.card.layer?.cornerCurve, .continuous, "the card's outline is Apple's continuous curve")
        // A drag past the window's edge carries the card part of the way, and on release it springs back
        overlay.card.moved?(CGPoint(x: -10_000, y: -10_000))
        XCTAssertLessThan(overlay.card.frame.minX, 8)
        XCTAssertGreaterThan(overlay.card.frame.minX, 8 - 640)
        overlay.card.released?(.zero)
        XCTAssertGreaterThanOrEqual(try XCTUnwrap(session.health.hudBounds).minX, 8)
        XCTAssertNil(overlay.hitTest(CGPoint(x: 600, y: 400)), "outside the card, clicks reach the app")
        XCTAssertNotNil(overlay.hitTest(CGPoint(x: 100, y: 100)), "the opaque card takes the clicks within its bounds")
        // Details takes the place of the charts at the same size; a second click returns them
        let size = overlay.card.frame.size
        overlay.card.activate?(.details)
        XCTAssertFalse(overlay.card.detailsScroll.isHidden)
        XCTAssertEqual(overlay.card.frame.size, size)
        XCTAssertEqual(overlay.card.detailsScroll.frame, FrameHealthCardFace.Layout(width: size.width, showsDetails: true).detailsArea)
        overlay.card.activate?(.details)
        XCTAssertTrue(overlay.card.detailsScroll.isHidden)
        let item = NSMenuItem(title: "Frame Health", action: #selector(ExactView.toggleFrameHealth(_:)), keyEquivalent: "")
        XCTAssertTrue(exact.validateMenuItem(item))
        XCTAssertEqual(item.title, "Frame Health")
        XCTAssertEqual(item.state, .on, "the shown card's item is checked")
        exact.toggleFrameHealth(nil)
        XCTAssertFalse(session.health.hudVisible)
        XCTAssertTrue(overlay.isHidden)
    }

    /// A build that links no frame health gives its sessions `NoFrameHealth`, and Develop keeps the item, its title
    /// dimmed in words, since AppKit lets no one choose a disabled item and the item explains instead
    func testWithoutTheFamilyDevelopsItemReadsDisabled() {
        _ = NSApplication.shared
        let link = FrameHealthLink.make
        FrameHealthLink.make = nil
        let session = ExactApp.shared.makeSession(label: "no-frame-health")
        FrameHealthLink.make = link
        defer { session.destroy() }
        XCTAssertTrue(session.frameHealth is NoFrameHealth)
        let exact = ExactView(session: session), host = NSView()
        session.frameHealthContainer = host
        let item = NSMenuItem(title: "Frame Health", action: #selector(ExactView.toggleFrameHealth(_:)), keyEquivalent: "")
        XCTAssertTrue(exact.validateMenuItem(item))
        XCTAssertEqual(item.title, "Frame Health Disabled")
        XCTAssertEqual(item.state, .off)
    }

    func testLiveCaptureRecordsStreamedCommitsAndStaysInactiveWhenIdle() throws {
        _ = NSApplication.shared
        let session = ExactApp.shared.makeSession(label: "mac-live-stream-commits")
        let window = NSWindow(contentRect: CGRect(x: 0, y: 0, width: 320, height: 240), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        let exact = ExactView(session: session)
        exact.frame = CGRect(x: 0, y: 0, width: 320, height: 240)
        window.contentView = exact
        defer { window.close(); session.destroy() }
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
        let cursor = try XCTUnwrap(baseline["cursor"] as? [String: Any])

        // An idle session with no commits or animations keeps the display link off and stays inactive.
        session.apply(wireBatch([]))
        let idle = health.metrics(cursor: cursor, extra: [:])
        let idleFrames = try XCTUnwrap(idle["frames"] as? [String: Any])
        XCTAssertEqual(idle["status"] as? String, "inactive")
        XCTAssertEqual(idleFrames["callbacks"] as? String, "0")
        XCTAssertEqual(idleFrames["intervals"] as? String, "0")
        XCTAssertEqual((idle["work"] as? [String: Any])?["records"] as? String, "0")
        XCTAssertNil(session.frames.link)

        // Streamed data commits outside the frame loop start the display link and record callbacks,
        // continuous intervals across empty intermediate ticks, and work records.
        let period = 1.0 / 60.0
        var t = CACurrentMediaTime() - 4 * period
        session.apply(wireBatch([["op": "props", "id": 2, "set": ["text": "tick 1"]]]))
        XCTAssertNotNil(session.frames.link)
        session.frames.tick(timestamp: t, targetTimestamp: t + period)
        // Intermediate refresh tick with no new chunk must keep the link running without resetting the interval run.
        t += period
        session.frames.tick(timestamp: t, targetTimestamp: t + period)
        XCTAssertNotNil(session.frames.link)
        XCTAssertEqual(health.snapshot().callbacks, 1, "intermediate wait tick must not record an idle callback")
        // Second and third streamed chunks advance intervals and work records continuously.
        for step in 2...3 {
            session.apply(wireBatch([["op": "props", "id": 2, "set": ["text": "tick \(step)"]]]))
            t += period
            session.frames.tick(timestamp: t, targetTimestamp: t + period)
        }
        let delta = health.metrics(cursor: cursor, extra: [:])
        let frames = try XCTUnwrap(delta["frames"] as? [String: Any])
        let work = try XCTUnwrap(delta["work"] as? [String: Any])
        XCTAssertEqual(frames["callbacks"] as? String, "3")
        XCTAssertEqual(frames["intervals"] as? String, "2")
        XCTAssertEqual(work["records"] as? String, "3")
        XCTAssertEqual(frames["missedFrames"] as? String, "0")

        _ = health.setAgentCapture("stop")
        XCTAssertNil(session.frames.link)
        XCTAssertEqual(health.snapshot().running, 0)
    }
}
#endif
