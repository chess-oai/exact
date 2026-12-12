import CoreFoundation
import Foundation
import QuartzCore
import XCTest
#if os(macOS)
import AppKit
#else
import UIKit
import UIKit.UIGestureRecognizerSubclass
#endif
@testable import ExactKit
@testable import ExactDrag
import ExactCore

// Exercise the production decoder even when a fixture is written as JSON values.
func batchFixture(ops: [[String: Any]], timers: Bool, motion: Bool, clock: Double?, error: String?, timerDueMs: Double? = nil, pending: Bool = false) -> Batch {
    let wire: [String: Any] = ["ops": ops, "timers": timers, "motion": motion,
        "clock": clock as Any? ?? NSNull(), "error": error as Any? ?? NSNull(),
        "timer_due_ms": timerDueMs as Any? ?? NSNull(), "pending": pending]
    return try! JSONDecoder().decode(Batch.self, from: JSONSerialization.data(withJSONObject: wire))
}

private final class ClockTicks: @unchecked Sendable {
    // The production timer and this oracle run only on the main run loop.
    var count = 0
    func tick() {
        precondition(Thread.isMainThread)
        count += 1
    }
}

final class SessionClockTimerTests: XCTestCase {
    /// LLP 1069.010: bare `requestFullscreen()` is the window's, so its owner performs or refuses it
    /// (the Mac app's `ExactWindowCommands`, the iOS app's refusal), as `exitFullscreen()`; with an id it
    /// stays the video's (LLP 1042 §3).
    func testBareRequestFullscreenIsTheWindowOwners() throws {
        final class Owner: ExactSessionDelegate {
            var commands: [String] = []
            func exactSession(_ session: ExactSession, command name: String, args: [Any]) { commands.append("\(name) \(args.count)") }
        }
        let owner = Owner()
        let session = ExactApp.shared.makeSession(delegate: owner)
        defer { session.destroy() }
        XCTAssertNil(session.boot(size: CGSize(width: 390, height: 844)).error)
        session.apply(wireBatch([["op": "command", "name": "requestFullscreen", "args": []],
                                 ["op": "command", "name": "requestFullscreen", "args": ["clip"]]]))
        let owned = { owner.commands.filter { $0.hasPrefix("requestFullscreen") } }
        waitFor("both commands delivered", facts: { "\(owner.commands)" }) {
            !owned().isEmpty && session.agent(#"{"op":"logs","since":0}"#).contains(#"requestFullscreen \"clip\" refused: no live node with that id"#) // JSON-escaped
        }
        XCTAssertEqual(owned(), ["requestFullscreen 0"])
        #if !os(macOS)
        let embedded = ExactApp.shared.makeSession()
        defer { embedded.destroy() }
        XCTAssertNil(embedded.boot(size: CGSize(width: 390, height: 844)).error)
        embedded.apply(wireBatch([["op": "command", "name": "requestFullscreen", "args": []]]))
        waitFor("delegate-less bare requestFullscreen refusal") {
            embedded.agent(#"{"op":"logs","since":0}"#).contains("requestFullscreen refused: this host has no window")
        }
        #endif
    }

    func testAgentLaunchPlaceDefaultsAndOverrides() {
        let defaults = LaunchPlace(environment: ["EXACT_AGENT": "1"])
        XCTAssertEqual(defaults.locale, "en-US")
        XCTAssertEqual(defaults.timeZone, "UTC")
        XCTAssertEqual(defaults.seed, 1)
        XCTAssertEqual(defaults.epoch, 1_767_225_600_000)
        XCTAssertNil(LaunchPlace(environment: [:]).epoch)
        let custom = LaunchPlace(environment: ["EXACT_AGENT": "1",
            "EXACT_AGENT_LOCALE": "fr-CA", "EXACT_AGENT_TIME_ZONE": "America/Toronto",
            "EXACT_AGENT_SEED": "4294967295", "EXACT_AGENT_EPOCH": "1790000000000"])
        XCTAssertEqual(custom.locale, "fr-CA")
        XCTAssertEqual(custom.timeZone, "America/Toronto")
        XCTAssertEqual(custom.seed, (1 << 32) - 1)
        // The launch seed is below 2^32 on every host (LLP 1116.005 D5): a
        // drawn one, and a given one past it is 1, as the agent's stream takes it.
        for _ in 0..<64 { XCTAssertLessThan(LaunchPlace(environment: [:]).seed, 1 << 32) }
        XCTAssertEqual(LaunchPlace(environment: ["EXACT_AGENT": "1", "EXACT_AGENT_SEED": "4294967296"]).seed, 1)
        XCTAssertEqual(custom.epoch, 1_790_000_000_000)
        // The Region's format: the agent's own, else none (the runner answers
        // the locale); off the agent, `Locale.current`.
        XCTAssertEqual(defaults.formatLocale, "")
        XCTAssertEqual(LaunchPlace(environment: ["EXACT_AGENT": "1", "EXACT_AGENT_FORMAT_LOCALE": "en-KR"]).formatLocale, "en-KR")
        XCTAssertEqual(LaunchPlace(environment: [:]).formatLocale, SessionFacts.currentFormatLocale)
        let session = ExactApp.shared.makeSession()
        defer { session.destroy() }
        let launch = session.launchPlace
        XCTAssertNil(session.boot(size: CGSize(width: 390, height: 844)).error)
        session.tellTime()
        session.tellTime()
        XCTAssertEqual(session.launchPlace, launch)
    }

    /// The table is chosen for the first preferred language a strings table serves, as the system chooses the
    /// bundle's localization, so their directions agree (#486).
    func testTheViewerLocaleIsTheFirstPreferredLanguageATableServes() {
        XCTAssertEqual(SessionFacts.viewerLocale(preferred: ["fr-FR", "ar-MA"], localizations: ["en", "ar"]), "ar-MA")
        XCTAssertEqual(SessionFacts.viewerLocale(preferred: ["zh-Hant-TW", "en"], localizations: ["en", "zh-hant"]), "zh-Hant-TW")
        XCTAssertEqual(SessionFacts.viewerLocale(preferred: ["en-GB", "ar"], localizations: ["en", "ar"]), "en-GB")
        XCTAssertEqual(SessionFacts.viewerLocale(preferred: ["fr-FR", "de"], localizations: ["en", "ar"]), "fr-FR", "none served: the runner takes the base")
        XCTAssertEqual(SessionFacts.viewerLocale(preferred: ["fr-FR"], localizations: []), "fr-FR")
    }

    /// The hour cycle the user forces is the format locale's `hc` keyword,
    /// read from the locale's preferred hour, and told again when Foundation
    /// says the locale changed. `hourPatternOverride` stands in for the
    /// setting, which a process cannot set for itself.
    func testTheFormatLocaleCarriesAForcedHourCycle() throws {
        let region = Locale(identifier: "en_US@rg=gbzzzz")
        XCTAssertEqual(SessionFacts.formatLocale(region, hourCycle: nil), "en-US-u-rg-gbzzzz")
        XCTAssertEqual(SessionFacts.formatLocale(region, hourCycle: .oneToTwelve), "en-US-u-hc-h12-rg-gbzzzz")
        XCTAssertEqual(SessionFacts.formatLocale(Locale(identifier: "en_KR"), hourCycle: .zeroToTwentyThree), "en-KR-u-hc-h23")
        XCTAssertEqual(SessionFacts.formatLocale(Locale(identifier: "en_US@hours=h11"), hourCycle: .zeroToTwentyThree), "en-US-u-hc-h23")
        // A cycle only where the person's preferred hour differs from the Region's.
        XCTAssertNil(SessionFacts.forcedHourCycle("h a", regional: "h a"))
        XCTAssertEqual(SessionFacts.forcedHourCycle("HH", regional: "h a"), .zeroToTwentyThree)
        XCTAssertEqual(SessionFacts.forcedHourCycle("h a", regional: "HH"), .oneToTwelve)
        XCTAssertEqual(SessionFacts.forcedHourCycle("Bh時", regional: "H時"), .oneToTwelve, "a day period other than a")
        XCTAssertEqual(SessionFacts.forcedHourCycle("HH 'h'", regional: "h a"), .zeroToTwentyThree, "a quoted h is no hour")
        XCTAssertNil(SessionFacts.forcedHourCycle("HH 'h'", regional: "HH"))
        defer {
            SessionFacts.hourPatternOverride = nil
            NotificationCenter.default.post(name: NSLocale.currentLocaleDidChangeNotification, object: nil) // any live session reads it back
        }
        // The Region's own cycle adds nothing; the other one is its keyword.
        let regional = DateFormatter.dateFormat(fromTemplate: "j", options: 0, locale: Locale(identifier: Locale.current.identifier)) ?? ""
        let twelve = SessionFacts.forcedHourCycle(regional, regional: "HH") == .oneToTwelve
        let own = twelve ? "h a" : "HH", other = twelve ? "HH" : "h a"
        let forced = SessionFacts.formatLocale(.current, hourCycle: twelve ? .zeroToTwentyThree : .oneToTwelve)
        SessionFacts.hourPatternOverride = own
        XCTAssertEqual(SessionFacts.currentFormatLocale, Locale.current.identifier(.bcp47))
        SessionFacts.hourPatternOverride = other
        XCTAssertEqual(SessionFacts.currentFormatLocale, forced)
        XCTAssertEqual(LaunchPlace(environment: ["EXACT_AGENT": "1"]).formatLocale, "")
        #if os(macOS)
        SessionFacts.hourPatternOverride = own
        let source = "shape Time\n  formatLocale: string\ncomponent App\n  resource time = exactTime() as shape Time\n  view\n    text time.formatLocale testId=\"format\"\n"
        let session = ExactSession(app: ExactApp.shared, label: "format-locale", launchPlace: LaunchPlace(environment: [:]))
        defer { session.destroy() }
        XCTAssertNil(session.boot(plan: try TableFixture.plan(source), size: CGSize(width: 390, height: 844)).error)
        func shows(_ tag: String) -> Bool { session.agent("{\"op\":\"tree\"}").contains("\"\(tag)\"") }
        func wait(for tag: String) -> Bool {
            let deadline = Date().addingTimeInterval(10)
            while !shows(tag), Date() < deadline { RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.05)) }
            return shows(tag)
        }
        XCTAssertTrue(wait(for: Locale.current.identifier(.bcp47)))
        SessionFacts.hourPatternOverride = other
        NotificationCenter.default.post(name: NSLocale.currentLocaleDidChangeNotification, object: nil)
        XCTAssertTrue(wait(for: forced), "the running app reads the forced cycle")
        XCTAssertEqual(session.launchPlace.formatLocale, forced)
        #endif
    }

    /// The session's clock stops while the system sleeps and the date does
    /// not, so the date at the clock's zero moves by the sleep: it is told
    /// again at the next timer's or frame's check (`followOffset`), and at
    /// once on a wake or a clock change. `machineDate` set ahead stands for
    /// the sleep or the clock being set.
    func testTheDateIsToldAgainAfterASleepOrAClockChange() throws {
        #if os(macOS)
        defer { ExactSession.machineDate = Date.init }
        let source = "shape Time\n  epochAtZero: number\ncomponent App\n  resource time = exactTime() as shape Time\n  view\n    text `${time.epochAtZero}`\n"
        let session = ExactSession(app: ExactApp.shared, label: "slept", launchPlace: LaunchPlace(environment: [:]))
        defer { session.destroy() }
        XCTAssertNil(session.boot(plan: try TableFixture.plan(source), size: CGSize(width: 390, height: 844)).error)
        func epoch() -> Double? { session.presenter.views.values.lazy.compactMap { $0.props["text"].flatMap(Double.init) }.first }
        func told(_ want: Double) -> Bool { epoch().map { abs($0 - want) < 1000 } ?? false }
        waitFor("the date") { epoch() != nil }
        let start = try XCTUnwrap(epoch())
        ExactSession.machineDate = { Date(timeIntervalSinceNow: 3600) }
        session.followOffset()
        waitFor("the date an hour on, at a check") { told(start + 3_600_000) }
        ExactSession.machineDate = { Date(timeIntervalSinceNow: 7200) }
        NotificationCenter.default.post(name: .NSSystemClockDidChange, object: nil)
        waitFor("the date two hours on, at a clock change") { told(start + 7_200_000) }
        ExactSession.machineDate = { Date(timeIntervalSinceNow: 10800) }
        NSWorkspace.shared.notificationCenter.post(name: NSWorkspace.didWakeNotification, object: NSWorkspace.shared)
        waitFor("the date three hours on, at a wake") { told(start + 10_800_000) }
        // Less than a second is the same date: nothing is told.
        ExactSession.machineDate = { Date(timeIntervalSinceNow: 10800.5) }
        session.followOffset()
        XCTAssertEqual(try XCTUnwrap(epoch()), start + 10_800_000, accuracy: 1000)
        #endif
    }

    /// A press right after a sleep, before any frame or notice checks the
    /// date, reads the date now: the input checks it first. A check the
    /// runtime refuses (here held, as over a restart's reset) tells nothing,
    /// so the next check tells the date though it has not moved since.
    func testAPressAfterASleepReadsTheDateNowAndARefusedTellIsToldAgain() throws {
        #if os(macOS)
        defer { ExactSession.machineDate = Date.init }
        let source = """
        shape Time
          epochAtZero: number
        component App
          resource time = exactTime() as shape Time
          state pressedAt = 0
          action stamp
            pressedAt = time.epochAtZero
          view
            column
              button press=stamp testId="stamp"
                text "Stamp"
              text `${pressedAt}` testId="stamped"
              text `${time.epochAtZero}` testId="epoch"
        """
        let session = ExactSession(app: ExactApp.shared, label: "slept-press", launchPlace: LaunchPlace(environment: [:]))
        defer { session.destroy() }
        XCTAssertNil(session.boot(plan: try TableFixture.plan(source + "\n"), size: CGSize(width: 390, height: 844)).error)
        func node(_ testId: String) -> UInt32? { session.presenter.views.values.first { $0.props["testId"] as? String == testId }?.id }
        func number(_ testId: String) -> Double? { node(testId).flatMap { session.presenter.views[$0]?.props["text"] as? String }.flatMap(Double.init) }
        waitFor("the date") { (number("epoch") ?? 0) > 0 }
        let start = try XCTUnwrap(number("epoch"))
        let stamp = try XCTUnwrap(node("stamp"))
        ExactSession.machineDate = { Date(timeIntervalSinceNow: 3600) }
        session.presenter.onPress?(stamp) // in this turn: no frame or notice runs first
        XCTAssertEqual(try XCTUnwrap(number("stamped")), start + 3_600_000, accuracy: 1000, "the press read the date after the sleep")

        ExactSession.machineDate = { Date(timeIntervalSinceNow: 7200) }
        session.runtime.held = true
        session.followOffset()
        session.runtime.held = false
        _ = session.runtime.takeHeldCalls()
        session.followOffset()
        waitFor("the refused date, told at the next check") { number("epoch").map { abs($0 - (start + 7_200_000)) < 1000 } ?? false }
        #endif
    }

    /// @ref #3888 — on the live clock (`clock == nil`, `launchPlace.epoch == nil`), `epochAtZero`
    /// is whole Unix milliseconds at boot and after a sleep/clock change, so a gated `after()`
    /// whose computed delay uses `time.epochAtZero` arms cleanly instead of failing with `TaskInterval`.
    func testLiveClockEpochAtZeroIsWholeMillisecondsAndArmsComputedAfterDelay() throws {
        #if os(macOS)
        defer { ExactSession.machineDate = Date.init }
        let source = """
        shape Time
          epochAtZero: number
          utcOffset: number
        component App
          resource time = exactTime() as shape Time
          state on = false
          state fired = 0
          task later when on key=time.epochAtZero
            after(86400000 - time.epochAtZero % 86400000, tick)
          action turnOn
            on = true
          action tick
            fired = fired + 1
          view
            column
              button press=turnOn testId="turn-on"
                text "Turn on"
              text `on ${on}` testId="on"
              text `${time.epochAtZero}` testId="epoch"
        """
        let session = ExactSession(app: ExactApp.shared, label: "live-epoch-after", launchPlace: LaunchPlace(environment: [:]))
        defer { session.destroy() }
        XCTAssertNil(session.clock, "uses the live Apple clock")
        XCTAssertNil(session.boot(plan: try TableFixture.plan(source + "\n"), size: CGSize(width: 390, height: 844)).error)
        func node(_ testId: String) -> UInt32? { session.presenter.views.values.first { $0.props["testId"] as? String == testId }?.id }
        func text(_ testId: String) -> String? { node(testId).flatMap { session.presenter.views[$0]?.props["text"] as? String } }
        waitFor("the live epoch") { (text("epoch").flatMap(Double.init) ?? 0) > 0 }
        let liveEpoch = try XCTUnwrap(text("epoch").flatMap(Double.init))
        XCTAssertEqual(liveEpoch.truncatingRemainder(dividingBy: 1), 0, "boot epochAtZero is whole milliseconds: \(liveEpoch)")
        XCTAssertEqual(session.dateNow().epoch.truncatingRemainder(dividingBy: 1), 0, "dateNow() epochAtZero is whole milliseconds")

        let turnOn = try XCTUnwrap(node("turn-on"))
        session.presenter.onPress?(turnOn)
        XCTAssertEqual(text("on"), "on true", "arming commit must not be refused with TaskInterval")
        XCTAssertFalse(session.agent(#"{"op":"logs","since":0}"#).contains("TaskInterval"))

        // A sub-millisecond sleep/clock jump also stays whole milliseconds and re-arms cleanly.
        ExactSession.machineDate = { Date(timeIntervalSinceNow: 3600.4321) }
        session.followOffset()
        waitFor("re-told epoch after sleep") {
            text("epoch").flatMap(Double.init).map { abs($0 - (liveEpoch + 3_600_000)) < 2000 } ?? false
        }
        let shifted = try XCTUnwrap(text("epoch").flatMap(Double.init))
        XCTAssertEqual(shifted.truncatingRemainder(dividingBy: 1), 0, "post-sleep epochAtZero is whole milliseconds: \(shifted)")
        XCTAssertFalse(session.agent(#"{"op":"logs","since":0}"#).contains("TaskInterval"))
        #endif
    }

    func testTargetedLayoutDigestStaysWithEachSessionsNode() throws {
        #if os(macOS)
        let a = ExactApp.shared.makeSession(), b = ExactApp.shared.makeSession()
        defer { a.destroy(); b.destroy() }
        XCTAssertNil(a.boot(size: CGSize(width: 390, height: 844)).error)
        XCTAssertNil(b.boot(size: CGSize(width: 390, height: 844)).error)
        func inspect(_ session: ExactSession, mapped: Bool) throws -> [String: Any] {
            let bytes = try XCTUnwrap(session.agent("{\"op\":\"tree\"}").data(using: .utf8))
            let tree = try XCTUnwrap(JSONSerialization.jsonObject(with: bytes) as? [String: Any])
            let roots = try XCTUnwrap(tree["roots"] as? [Int])
            let id = try XCTUnwrap(roots.first)
            let reply = session.agentInstance.layout(["id": id, "plan": mapped])
            let node = try XCTUnwrap(reply["node"] as? [String: Any])
            XCTAssertEqual(node["id"] as? Int, id)
            return node
        }
        XCTAssertNil(try inspect(a, mapped: false)["planDigest"])
        let first = try inspect(a, mapped: true)
        let digest = try XCTUnwrap(first["planDigest"] as? String)
        XCTAssertEqual(digest.count, 64)
        XCTAssertNil(try inspect(b, mapped: false)["planDigest"])
        XCTAssertEqual(try inspect(b, mapped: true)["planDigest"] as? String, digest)
        XCTAssertEqual(try inspect(a, mapped: true)["planDigest"] as? String, digest)
        XCTAssertNil(first["plan"], "inspection must not carry the plan or its text")
        #endif
    }

    func testAgentPreferencesReachEveryLiveSession() throws {
        #if os(macOS)
        let before = DisplayPreferences.agent
        let reader = DisplayPreferences.agentScreenReader
        DisplayPreferences.agentScreenReader = "off"
        defer { DisplayPreferences.agent = before; DisplayPreferences.agentScreenReader = reader }
        DisplayPreferences.agent = (false, false)
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }
        let source = "shape Preferences\n  screenReader: string\n  prefersReducedMotion: bool\n  prefersReducedTransparency: bool\ncomponent App\n  resource prefs = exactViewport() as shape Preferences\n  view\n    column\n      text prefs.screenReader\n      text (prefs.prefersReducedMotion ? \"reduce motion\" : \"allow motion\")\n      text (prefs.prefersReducedTransparency ? \"reduce transparency\" : \"allow transparency\")\n"
        try source.write(to: dir.appendingPathComponent("app.contract"), atomically: true, encoding: .utf8)
        let compiler = Process()
        compiler.executableURL = URL(fileURLWithPath: try XCTUnwrap(ProcessInfo.processInfo.environment["EXACT_CONTRACT"], "build.mjs --test builds the Contract compiler and names it"))
        compiler.arguments = ["build", dir.appendingPathComponent("app.contract").path, "-o", dir.appendingPathComponent("app.plan").path]
        try compiler.run(); compiler.waitUntilExit()
        XCTAssertEqual(compiler.terminationStatus, 0)
        let plan = try Data(contentsOf: dir.appendingPathComponent("app.plan"))
        let a = ExactApp.shared.makeSession(), b = ExactApp.shared.makeSession()
        defer { a.destroy(); b.destroy() }
        for session in [a, b] {
            XCTAssertNil(session.boot(plan: plan, size: CGSize(width: 390, height: 844)).error)
        }
        XCTAssertTrue(a.presenter.views.values.contains { $0.props["text"] == "off" })
        let reply = a.agentInstance.prefer(["media": ["prefers-reduced-motion": "reduce", "prefers-reduced-transparency": "reduce"], "page": ["screen-reader": "on"]])
        XCTAssertNil(reply["error"])
        for session in [a, b] {
            let words = session.presenter.views.values.compactMap { $0.props["text"] }
            XCTAssertTrue(words.contains("on"), "\(session.label): \(words)")
            XCTAssertTrue(words.contains("reduce motion"), "\(session.label): \(words)")
            XCTAssertTrue(words.contains("reduce transparency"), "\(session.label): \(words)")
        }
        let c = ExactApp.shared.makeSession()
        defer { c.destroy() }
        XCTAssertNil(c.boot(plan: plan, size: CGSize(width: 390, height: 844)).error)
        XCTAssertTrue(c.presenter.views.values.contains { $0.props["text"] == "reduce motion" })
        XCTAssertTrue(c.presenter.views.values.contains { $0.props["text"] == "on" })
        for reading in ["off", "unknown", "on"] {
            XCTAssertNil(a.agentInstance.prefer(["page": ["screen-reader": reading]])["error"])
            for session in [a, b, c] {
                XCTAssertTrue(session.presenter.views.values.contains { $0.props["text"] == reading })
            }
        }
        #endif
    }

    #if os(macOS)
    func testSquareMonitorKeepsItsNaturalOrientation() {
        let size = CGSize(width: 1920, height: 1920)
        XCTAssertEqual((0..<4).map { DisplayPreferences.desktopOrientationBits(size, $0) >> 20 }, [16, 21, 26, 31])
    }
    #endif

    func testScreenNotificationsRepublishDynamicRange() throws {
        #if os(macOS)
        let old = DisplayRange.pinned
        defer { DisplayRange.pinned = old }
        DisplayRange.pinned = 1
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }
        let source = "shape Display\n  dynamicRange: string\ncomponent App\n  resource display = exactViewport() as shape Display\n  view\n    text display.dynamicRange\n"
        try source.write(to: dir.appendingPathComponent("app.contract"), atomically: true, encoding: .utf8)
        let compiler = Process()
        compiler.executableURL = URL(fileURLWithPath: try XCTUnwrap(ProcessInfo.processInfo.environment["EXACT_CONTRACT"]))
        compiler.arguments = ["build", dir.appendingPathComponent("app.contract").path, "-o", dir.appendingPathComponent("app.plan").path]
        try compiler.run(); compiler.waitUntilExit()
        XCTAssertEqual(compiler.terminationStatus, 0)
        let session = ExactApp.shared.makeSession()
        defer { session.destroy() }
        let view = ExactView(session: session)
        XCTAssertNil(session.boot(plan: try Data(contentsOf: dir.appendingPathComponent("app.plan")), size: CGSize(width: 100, height: 100)).error)
        XCTAssertTrue(session.presenter.views.values.contains { $0.props["text"] == "standard" })
        DisplayRange.pinned = 4 // no preferences notification: only the screen change below
        NotificationCenter.default.post(name: NSApplication.didChangeScreenParametersNotification, object: NSApplication.shared)
        XCTAssertTrue(session.presenter.views.values.contains { $0.props["text"] == "high" })
        withExtendedLifetime(view) {}
        #endif
    }

    private func run(_ mode: RunLoop.Mode, seconds: TimeInterval) {
        let end = Date(timeIntervalSinceNow: seconds)
        while Date() < end && RunLoop.main.run(mode: mode, before: end) {}
    }

    /// Runs `mode` until `ticks` has ticked, for `seconds` at most. A timer
    /// firing does not end a run-loop pass, so each pass is 10 ms at most.
    private func run(_ mode: RunLoop.Mode, untilTicked ticks: ClockTicks, seconds: TimeInterval = 2) {
        let end = Date(timeIntervalSinceNow: seconds)
        while ticks.count == 0 && Date() < end {
            RunLoop.main.run(mode: mode, before: min(end, Date(timeIntervalSinceNow: 0.01)))
        }
    }

    private func trackingMode() -> RunLoop.Mode {
        // Model the existing AppKit tracking/common-mode membership without
        // a window, synthetic delegate notification or an agent clock.
        let mode = RunLoop.Mode("ExactSessionClockTrackingTest")
        CFRunLoopAddCommonMode(CFRunLoopGetMain(), CFRunLoopMode(rawValue: mode.rawValue as CFString))
        return mode
    }

    func testClockRunsInDefaultMode() {
        XCTAssertTrue(Thread.isMainThread)
        let ticks = ClockTicks()
        let timer = SessionClockTimer.schedule(after: 0.025) { _ in ticks.tick() }
        defer { timer.invalidate() }
        XCTAssertEqual(timer.timeInterval, 0)
        run(.default, untilTicked: ticks)
        XCTAssertGreaterThan(ticks.count, 0)
    }

    func testClockPreservesInitialDeadlineAndOnlyFiresOnce() {
        let before = Date(), ticks = ClockTicks()
        let timer = SessionClockTimer.schedule(after: 0.05) { _ in ticks.tick() }
        let after = Date()
        defer { timer.invalidate() }
        XCTAssertGreaterThanOrEqual(timer.fireDate, before.addingTimeInterval(0.05))
        XCTAssertLessThanOrEqual(timer.fireDate, after.addingTimeInterval(0.05))
        run(.default, seconds: 0.2)
        XCTAssertEqual(ticks.count, 1)
        XCTAssertFalse(timer.isValid)
    }

    func testEveryOrdinaryDeadlineUsesANativeWake() {
        XCTAssertEqual(SessionClockTimer.wake(due: 116, now: 100), .timeout(16))
        XCTAssertEqual(SessionClockTimer.wake(due: 0, now: 100), .timeout(0))
        XCTAssertEqual(SessionClockTimer.wake(due: 1100, now: 100), .timeout(1000))
        XCTAssertEqual(SessionClockTimer.wake(due: nil, now: 100), .none)
        XCTAssertEqual(SessionClockTimer.wake(due: 116, now: 100, agent: true), .none)
    }

    func testNearTimersNeverAddDisplayLinkDemandAndKeepAnUnchangedWake() throws {
        let session = ExactApp.shared.makeSession()
        defer { session.destroy() }
        session.clock = nil
        let due = session.now() + 40
        let empty = batchFixture(ops: [], timers: true, motion: false, clock: nil, error: nil, timerDueMs: due)
        session.applyUnlessEmpty(empty)
        XCTAssertFalse(session.frames.timerSoon)
        XCTAssertNil(session.frames.link)
        let timer = try XCTUnwrap(session.clockTimer)
        for _ in 0..<3 {
            session.applyUnlessEmpty(empty)
            XCTAssertTrue(session.clockTimer === timer)
            XCTAssertFalse(session.frames.timerSoon)
        }
        session.apply(empty)
        XCTAssertTrue(session.clockTimer === timer)
        XCTAssertNil(session.frames.link)
    }

    func testNestedTransformBatchPreservesTimerDeadline() throws {
        let session = ExactApp.shared.makeSession()
        defer { session.destroy() }
        session.clock = nil
        for delta in [16.0, 1000.0] {
            let due = session.now() + delta
            let data = try JSONSerialization.data(withJSONObject: ["accepted": true,
                "batch": ["ops": [], "timers": true, "timer_due_ms": due]])
            let reply = try XCTUnwrap(TransformDragReply(data))
            XCTAssertEqual(reply.batch.timerDueMs, due)
            session.apply(reply.batch)
            XCTAssertFalse(session.frames.timerSoon)
            XCTAssertNil(session.frames.link)
            XCTAssertNotNil(session.clockTimer)
        }
    }

    func testSlowTimerDoesNotRunDisplayLinkBetweenTicks() {
        let session = ExactApp.shared.makeSession()
        defer { session.destroy() }
        session.clock = nil
        session.scheduleClock(due: session.now() + 16)
        XCTAssertFalse(session.frames.timerSoon)
        XCTAssertNil(session.frames.link)
        XCTAssertNotNil(session.clockTimer)
        session.scheduleClock(due: session.now() + 1000)
        XCTAssertFalse(session.frames.timerSoon)
        XCTAssertNil(session.frames.link)
        XCTAssertNotNil(session.clockTimer)
        session.scheduleClock(due: nil)
        XCTAssertNil(session.clockTimer)
    }

    func testClockRunsWhileTrackingModeIsActive() {
        XCTAssertTrue(Thread.isMainThread)
        let mode = trackingMode(), ticks = ClockTicks()
        let timer = SessionClockTimer.schedule(after: 0.025) { _ in ticks.tick() }
        defer { timer.invalidate() }
        run(mode, untilTicked: ticks)
        XCTAssertGreaterThan(ticks.count, 0, "tracking must not suspend the session clock")
    }

    func testClockInvalidationRemovesTrackingDelivery() {
        XCTAssertTrue(Thread.isMainThread)
        let mode = trackingMode(), ticks = ClockTicks()
        let timer = SessionClockTimer.schedule(after: 0.025) { _ in ticks.tick() }
        run(mode, untilTicked: ticks)
        XCTAssertGreaterThan(ticks.count, 0)
        timer.invalidate()
        let stopped = ticks.count
        run(mode, seconds: 0.1)
        XCTAssertFalse(timer.isValid)
        XCTAssertEqual(ticks.count, stopped)
    }
}


extension SessionClockTimerTests {
    func testTimerAdmissionObservationsResampleDemandAndEveryIdleTerm() {
        var observation = TimerAdmissions.Observation(now: 100, waits: [-1, -1, -1, -2])
        XCTAssertTrue(observation.idle)
        XCTAssertEqual(observation.kinds, 4 | 8)
        observation.frame = true
        XCTAssertEqual(observation.kinds, 2 | 4 | 8)
        observation.frame = false
        for term in 0..<5 {
            var blocked = observation
            switch term {
            case 0: blocked.scrolling = true
            case 1: blocked.motion = true
            case 2: blocked.applying = true
            case 3: blocked.waits[1] = -2
            default: blocked.next = blocked.now + 1000 / 60
            }
            XCTAssertFalse(blocked.idle, "Idle term \(term) blocks admission")
        }
        observation.next = (observation.now + 1000 / 60).nextUp
        XCTAssertTrue(observation.idle)
        observation.scrolling = true
        XCTAssertEqual(observation.kinds, 0)
        observation.hidden = true
        XCTAssertTrue(observation.idle)
        XCTAssertEqual(observation.kinds, 2 | 4 | 8)
        observation.hidden = false; observation.scrolling = false
        observation.tasks = true
        XCTAssertFalse(observation.idle)
        XCTAssertEqual(observation.kinds, 8)
        observation.tasks = false; observation.next = nil; observation.lastUpdate = observation.now
        XCTAssertFalse(observation.idle)
        observation.update = true
        XCTAssertEqual(observation.kinds, 4 | 8)
        observation.update = false
        observation.now += 1000 / 60
        XCTAssertFalse(observation.idle)
        observation.now = observation.now.nextUp; observation.next = nil
        XCTAssertTrue(observation.idle)
        XCTAssertEqual(observation.kinds, 4 | 8)
    }

    func testHeldFiringsWaitForEligibleObservationsWithoutRequestingOwnerWork() {
        for index in 0..<4 {
            var observation = TimerAdmissions.Observation(now: 100, lastUpdate: 100, scrolling: true,
                                                        waits: Array(repeating: -1, count: 4))
            observation.waits[index] = -2
            XCTAssertFalse(observation.eligible, "An ineligible held firing needs no owner turn")
            observation.frame = true
            XCTAssertEqual(observation.eligible, index == 0)
            observation.frame = false; observation.update = true
            XCTAssertEqual(observation.eligible, index == 1)
            observation.update = false; observation.scrolling = false
            XCTAssertEqual(observation.eligible, index == 2)
            observation.waits[index] = 101
            XCTAssertFalse(observation.eligible)
            observation.waits[index] = 100
            XCTAssertTrue(observation.eligible, "A nominal deadline still needs its first holding check")
        }
    }

    func testTolerantWakesUseNativeTimerTolerance() {
        XCTAssertEqual(SessionClockTimer.wake(due: 100, now: 0), .timeout(100))
        XCTAssertEqual(SessionClockTimer.wake(due: 100, now: 0), .timeout(100))
        let timer = SessionClockTimer.schedule(after: 100, tolerance: 0.05) { _ in XCTFail("The test invalidates its timer before it is due") }
        XCTAssertEqual(timer.tolerance, 0.05)
        timer.invalidate()
    }

    func testTimerAdmissionMetadataUsesTheProductionBatchDecoder() throws {
        let batch = try JSONDecoder().decode(Batch.self, from: Data("{\"ops\":[],\"timers\":true,\"motion\":false,\"waits\":[-2,50,-1,100],\"waitContinue\":true,\"nativeTimers\":[{\"index\":0,\"generation\":\"18446744073709551615\",\"due\":100,\"interval\":100,\"tolerance\":25,\"once\":true}]}".utf8))
        XCTAssertEqual(batch.timerWaits, [-2, 50, -1, 100])
        XCTAssertTrue(batch.waitContinue)
        XCTAssertEqual(batch.nativeTimers?.first?.tolerance, 25)
        XCTAssertEqual(batch.nativeTimers?.first?.generation, UInt64.max)
    }
}

#if canImport(UIKit)
extension SessionClockTimerTests {
    private final class ScrollTouch: TimerScrollTouch {
        // uikit receives no system touch sequence in a unit test; retain the requested state.
        private var phase = UIGestureRecognizer.State.possible
        override var state: UIGestureRecognizer.State { get { phase } set { phase = newValue } }
    }

    func testScrollTouchObservationFinishesAfterEndingOrCancellingTheLastFinger() {
        for cancelled in [false, true] {
            let observer = ScrollTouch(changed: {})
            let pan = UIPanGestureRecognizer()
            let first = UITouch(), second = UITouch(), event = UIEvent()
            observer.touchesBegan([first, second], with: event)
            XCTAssertTrue(observer.held)
            observer.touchesEnded([first], with: event)
            XCTAssertEqual(observer.state, .possible, "the remaining finger still holds timer admission")
            XCTAssertTrue(observer.held)
            if cancelled { observer.touchesCancelled([second], with: event) }
            else { observer.touchesEnded([second], with: event) }
            XCTAssertEqual(observer.state, .failed, "an observer must finish so UIKit can reset the scroll and system gestures after a Home cancellation")
            XCTAssertFalse(observer.held)
            XCTAssertFalse(observer.cancelsTouchesInView)
            XCTAssertFalse(observer.canPrevent(pan))
            XCTAssertFalse(observer.canBePrevented(by: pan))
        }
    }
}
#endif
