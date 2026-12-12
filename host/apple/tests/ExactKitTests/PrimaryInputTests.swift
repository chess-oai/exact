import XCTest
import ExactCore
#if os(macOS)
import AppKit
#else
import UIKit
#endif
@testable import ExactKit

/// LLP 1132 D10: `exactViewport().pointer` and `.hover` by device class, an
/// iPad with a trackpad or mouse answering as the pointing device, and the
/// agent's `prefer pointer` and `prefer hover` reaching the runtime.
final class PrimaryInputTests: XCTestCase {
    func testScreenReaderReadingAndResumeNotifications() {
        let saved = DisplayPreferences.agentScreenReader
        defer { DisplayPreferences.agentScreenReader = saved }
        DisplayPreferences.agentScreenReader = nil
        #if os(macOS)
        let expected = NSWorkspace.shared.isVoiceOverEnabled
        let resume = NSApplication.didBecomeActiveNotification
        #else
        let expected = UIAccessibility.isVoiceOverRunning
        let resume = UIApplication.didBecomeActiveNotification
        #endif
        XCTAssertEqual(DisplayPreferences.screenReader, expected ? "on" : "off")
        let bits = DisplayPreferences.bits(systemDark: false)
        XCTAssertEqual((bits >> 17) & 3, expected ? 2 : 1)
        var changes = 0
        let tokens = DisplayPreferences.observe { changes += 1 }
        NotificationCenter.default.post(name: resume, object: nil)
        XCTAssertGreaterThan(changes, 0)
        #if os(macOS)
        let beforeWake = changes
        NSWorkspace.shared.notificationCenter.post(name: NSWorkspace.didWakeNotification, object: nil)
        XCTAssertGreaterThan(changes, beforeWake)
        #else
        let beforeVoiceOver = changes
        NotificationCenter.default.post(name: UIAccessibility.voiceOverStatusDidChangeNotification, object: nil)
        XCTAssertGreaterThan(changes, beforeVoiceOver)
        #endif
        for reading in ["on", "off", "unknown"] {
            DisplayPreferences.agentScreenReader = reading
            XCTAssertEqual(DisplayPreferences.screenReader, reading)
        }
        DisplayPreferences.forget(tokens)
        let before = changes
        NotificationCenter.default.post(name: resume, object: nil)
        XCTAssertEqual(changes, before)
    }
    func testATouchScreenWithAPointingDeviceIsFineAndHovers() {
        XCTAssertEqual(Preferences.primaryInput(touchScreen: true), [.coarsePointer, .noHover], "a finger")
        XCTAssertEqual(Preferences.primaryInput(touchScreen: true, pointingDevice: true), [], "an iPad with a trackpad: fine, hover")
        XCTAssertEqual(Preferences.primaryInput(touchScreen: false), [], "a Mac")
        XCTAssertEqual(Preferences.primaryInput(touchScreen: false, focusEngine: true), [.noPointer, .noHover], "a remote")
        // The iPad's own decision, from the mouse GameController reports (`GCMouse.current`).
        XCTAssertEqual(DisplayPreferences.touchScreenInput(mouse: NSObject()).intersection([.coarsePointer, .noPointer, .noHover]), [], "a trackpad attached: fine, hover")
        XCTAssertEqual(DisplayPreferences.touchScreenInput(mouse: nil), [.coarsePointer, .noHover], "none: coarse")
    }

    func testPrimaryInputMatrixPreservesBits5To7AndSetsBit25OnlyForTouchScreenWithMouse() {
        let primaryBits: Preferences = [.coarsePointer, .noPointer, .noHover]
        for touchScreen in [false, true] {
            for focusEngine in [false, true] {
                for pointingDevice in [false, true] {
                    for touchScreenPresent in [false, true] {
                        let mainPrimary: Preferences = {
                            if focusEngine { return [.noPointer, .noHover] }
                            if touchScreen && !pointingDevice { return [.coarsePointer, .noHover] }
                            return []
                        }()
                        let got = Preferences.primaryInput(
                            touchScreen: touchScreen,
                            focusEngine: focusEngine,
                            pointingDevice: pointingDevice,
                            touchScreenPresent: touchScreenPresent
                        )
                        let row = "(touchScreen: \(touchScreen), focusEngine: \(focusEngine), pointingDevice: \(pointingDevice), touchScreenPresent: \(touchScreenPresent))"
                        XCTAssertEqual(got.intersection(primaryBits), mainPrimary, row)
                        let expectExtraCoarse = touchScreen && !focusEngine && pointingDevice && touchScreenPresent
                        XCTAssertEqual(got.contains(.extraCoarsePointer), expectExtraCoarse, row)
                        XCTAssertEqual(got.rawValue & ~(primaryBits.rawValue | Preferences.extraCoarsePointer.rawValue), 0, row)
                        XCTAssertFalse(got.contains(.extraCoarsePointer) && !got.intersection(primaryBits).isEmpty, row)
                    }
                }
            }
        }
        XCTAssertFalse(Preferences.platformInput.contains(.extraCoarsePointer))
    }

    func testTouchScreenInputTable() {
        let mouse = NSObject()
        XCTAssertEqual(DisplayPreferences.touchScreenInput(mouse: nil, touchScreenPresent: true), [.coarsePointer, .noHover], "iPad without mouse")
        XCTAssertEqual(DisplayPreferences.touchScreenInput(mouse: mouse, touchScreenPresent: true), [.extraCoarsePointer], "iPad with mouse")
        XCTAssertEqual(DisplayPreferences.touchScreenInput(mouse: nil, touchScreenPresent: false), [.coarsePointer, .noHover], "Mac iPad app or Catalyst without mouse")
        XCTAssertEqual(DisplayPreferences.touchScreenInput(mouse: mouse, touchScreenPresent: false), [], "Mac iPad app or Catalyst with mouse")
    }

    func testAgentSubstituteNormalizesExtraInputBits() {
        let saved = DisplayPreferences.agentInput
        defer { DisplayPreferences.agentInput = saved }
        let cases: [(substitute: Preferences, expected: Preferences)] = [
            ([], []),
            ([.noHover], [.noHover]),
            ([.coarsePointer], [.coarsePointer]),
            ([.coarsePointer, .noHover], [.coarsePointer, .noHover]),
            ([.noPointer], [.noPointer]),
            ([.noPointer, .noHover], [.noPointer, .noHover]),
            // Genuine secondary capabilities survive normalization.
            ([.extraCoarsePointer], [.extraCoarsePointer]),
            ([.coarsePointer, .noHover, .extraFinePointer, .extraHover], [.coarsePointer, .noHover, .extraFinePointer, .extraHover]),
            // Redundant extra bits already implied by primary are stripped.
            ([.extraFinePointer, .extraHover], []),
            ([.coarsePointer, .noHover, .extraCoarsePointer], [.coarsePointer, .noHover]),
        ]
        for (substitute, expected) in cases {
            DisplayPreferences.agentInput = substitute
            XCTAssertEqual(DisplayPreferences.input, expected, "substitute rawValue=\(substitute.rawValue)")
            let word = DisplayPreferences.bits(systemDark: false)
            XCTAssertEqual(word & (7 << 5), expected.rawValue & (7 << 5), "primary bits for \(substitute.rawValue)")
            XCTAssertEqual(word & (7 << 25), expected.rawValue & (7 << 25), "extra bits for \(substitute.rawValue)")
        }
    }

    #if os(iOS)
    func testTouchScreenConstantAndDefaultOnSimulator() {
        #if targetEnvironment(simulator)
        XCTAssertTrue(DisplayPreferences.hasTouchScreen)
        XCTAssertEqual(DisplayPreferences.touchScreenInput(mouse: NSObject()), [.extraCoarsePointer])
        #elseif targetEnvironment(macCatalyst)
        XCTAssertFalse(DisplayPreferences.hasTouchScreen)
        XCTAssertEqual(DisplayPreferences.touchScreenInput(mouse: NSObject()), [])
        #endif
        XCTAssertFalse(Preferences(traits: UITraitCollection()).contains(.extraCoarsePointer))
    }
    #else
    func testNonIOSHasNoTouchScreen() {
        XCTAssertFalse(DisplayPreferences.hasTouchScreen)
        XCTAssertEqual(DisplayPreferences.touchScreenInput(mouse: NSObject()), [])
    }
    #endif

    #if os(macOS)
    private static let plan: Result<Data, Error> = Result {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }
        let source = "shape Viewport\n  pointer: string\n  hover: string\ncomponent App\n  resource viewport = exactViewport() as shape Viewport\n  view\n    text `${viewport.pointer} ${viewport.hover}`\n"
        try source.write(to: dir.appendingPathComponent("app.contract"), atomically: true, encoding: .utf8)
        let compiler = Process()
        compiler.executableURL = URL(fileURLWithPath: try XCTUnwrap(ProcessInfo.processInfo.environment["EXACT_CONTRACT"], "build.mjs --test builds the Contract compiler and names it"))
        compiler.arguments = ["build", dir.appendingPathComponent("app.contract").path, "-o", dir.appendingPathComponent("app.plan").path]
        try compiler.run(); compiler.waitUntilExit()
        XCTAssertEqual(compiler.terminationStatus, 0)
        return try Data(contentsOf: dir.appendingPathComponent("app.plan"))
    }

    func testPreferPointerAndHoverReachExactViewport() throws {
        let saved = DisplayPreferences.agentInput
        defer { DisplayPreferences.agentInput = saved }
        let session = ExactApp.shared.makeSession(label: "primary-input")
        defer { session.destroy() }
        XCTAssertNil(session.boot(plan: try Self.plan.get(), size: CGSize(width: 390, height: 844)).error)
        let said = { session.presenter.views.values.compactMap { $0.props["text"] }.first { $0.contains(" ") } }
        XCTAssertEqual(said(), "fine hover", "a Mac's")
        let reply = session.agentInstance.prefer(["media": ["pointer": "coarse", "hover": "none"]])
        XCTAssertEqual((reply["media"] as? [String: Any])?["pointer"] as? String, "coarse")
        XCTAssertEqual(said(), "coarse none")
        let refused = session.agentInstance.prefer(["media": ["pointer": "none", "hover": "sometimes"]])
        XCTAssertEqual(refused["malformed"] as? Bool, true)
        XCTAssertEqual(said(), "coarse none", "nothing applied")
        _ = session.agentInstance.prefer(["media": ["pointer": "none"]])
        XCTAssertEqual(said(), "none none")
    }

    private static let anyInputPlan: Result<Data, Error> = Result {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }
        let source = "shape Viewport\n  pointer: string\n  hover: string\n  anyPointer: string[]\n  anyHover: string\ncomponent App\n  resource viewport = exactViewport() as shape Viewport\n  view\n    text `${viewport.pointer} ${viewport.hover} ${viewport.anyPointer.includes(\"coarse\")} ${viewport.anyHover}`\n"
        try source.write(to: dir.appendingPathComponent("app.contract"), atomically: true, encoding: .utf8)
        let compiler = Process()
        compiler.executableURL = URL(fileURLWithPath: try XCTUnwrap(ProcessInfo.processInfo.environment["EXACT_CONTRACT"], "build.mjs --test builds the Contract compiler and names it"))
        compiler.arguments = ["build", dir.appendingPathComponent("app.contract").path, "-o", dir.appendingPathComponent("app.plan").path]
        try compiler.run(); compiler.waitUntilExit()
        XCTAssertEqual(compiler.terminationStatus, 0)
        return try Data(contentsOf: dir.appendingPathComponent("app.plan"))
    }

    func testIPadWithMouseKeepsCoarseInAnyPointerThroughRunner() throws {
        let session = ExactApp.shared.makeSession(label: "ipad-any-pointer")
        defer { session.destroy() }
        XCTAssertNil(session.boot(plan: try Self.anyInputPlan.get(), size: CGSize(width: 390, height: 844)).error)
        let said = { session.presenter.views.values.compactMap { $0.props["text"] }.first { $0.contains(" ") } }
        let iPadWithMouse = Preferences(
            reducedMotion: false, reducedTransparency: false, contrast: "no-preference", dark: false,
            input: DisplayPreferences.touchScreenInput(mouse: NSObject(), touchScreenPresent: true),
            gamut: "srgb", highDynamicRange: false, boldText: false
        )
        session.apply(session.runtime.setPreferences(iPadWithMouse.rawValue))
        XCTAssertEqual(said(), "fine hover true hover", "iPad with a trackpad or mouse attached")
        let macIPadAppWithMouse = Preferences(
            reducedMotion: false, reducedTransparency: false, contrast: "no-preference", dark: false,
            input: DisplayPreferences.touchScreenInput(mouse: NSObject(), touchScreenPresent: false),
            gamut: "srgb", highDynamicRange: false, boldText: false
        )
        session.apply(session.runtime.setPreferences(macIPadAppWithMouse.rawValue))
        XCTAssertEqual(said(), "fine hover false hover", "Mac running an iPad app or Catalyst with a mouse")
        let iPadWithoutMouse = Preferences(
            reducedMotion: false, reducedTransparency: false, contrast: "no-preference", dark: false,
            input: DisplayPreferences.touchScreenInput(mouse: nil, touchScreenPresent: true),
            gamut: "srgb", highDynamicRange: false, boldText: false
        )
        session.apply(session.runtime.setPreferences(iPadWithoutMouse.rawValue))
        XCTAssertEqual(said(), "coarse none true none", "iPad without a mouse")
        let macOwn = Preferences(
            reducedMotion: false, reducedTransparency: false, contrast: "no-preference", dark: false,
            input: .platformInput,
            gamut: "srgb", highDynamicRange: false, boldText: false
        )
        session.apply(session.runtime.setPreferences(macOwn.rawValue))
        XCTAssertEqual(said(), "fine hover false hover", "Mac's own input")
    }

    func testPreferAnyPointerAndAnyHoverReachExactViewport() throws {
        let saved = DisplayPreferences.agentInput
        defer { DisplayPreferences.agentInput = saved }
        DisplayPreferences.agentInput = .platformInput
        let session = ExactApp.shared.makeSession(label: "prefer-any-input")
        defer { session.destroy() }
        XCTAssertNil(session.boot(plan: try Self.anyInputPlan.get(), size: CGSize(width: 390, height: 844)).error)
        let said = { session.presenter.views.values.compactMap { $0.props["text"] }.first { $0.contains(" ") } }
        XCTAssertEqual(said(), "fine hover false hover")

        let hybrid = session.agentInstance.prefer(["media": ["any-pointer": "fine coarse"]])
        XCTAssertEqual((hybrid["media"] as? [String: Any])?["any-pointer"] as? String, "coarse fine")
        XCTAssertEqual((hybrid["media"] as? [String: Any])?["any-hover"] as? String, "hover")
        XCTAssertEqual(said(), "fine hover true hover")

        // Changing pointer without naming any-pointer moves anyPointer with it.
        let touch = session.agentInstance.prefer(["media": ["pointer": "coarse", "hover": "none"]])
        XCTAssertEqual((touch["media"] as? [String: Any])?["any-pointer"] as? String, "coarse")
        XCTAssertEqual((touch["media"] as? [String: Any])?["any-hover"] as? String, "none")
        XCTAssertEqual(said(), "coarse none true none")

        // Secondary fine + hover beside coarse primary.
        let both = session.agentInstance.prefer(["media": ["any-pointer": "coarse fine", "any-hover": "hover"]])
        XCTAssertEqual((both["media"] as? [String: Any])?["any-pointer"] as? String, "coarse fine")
        XCTAssertEqual((both["media"] as? [String: Any])?["any-hover"] as? String, "hover")
        XCTAssertEqual(said(), "coarse none true hover")

        // Inconsistent combination is refused and leaves state unchanged.
        let reset = session.agentInstance.prefer(["media": ["pointer": "fine", "hover": "hover"]])
        XCTAssertEqual((reset["media"] as? [String: Any])?["any-pointer"] as? String, "fine")
        let conflictPtr = session.agentInstance.prefer(["media": ["any-pointer": "coarse"]])
        XCTAssertNotNil(conflictPtr["error"])
        XCTAssertNil(conflictPtr["malformed"])
        let conflictHover = session.agentInstance.prefer(["media": ["any-hover": "none"]])
        XCTAssertNotNil(conflictHover["error"])
        let badValue = session.agentInstance.prefer(["media": ["any-pointer": "both"]])
        XCTAssertEqual(badValue["malformed"] as? Bool, true)
        XCTAssertEqual(said(), "fine hover false hover")
    }
    #endif
}
