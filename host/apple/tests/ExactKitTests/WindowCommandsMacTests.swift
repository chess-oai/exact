#if os(macOS)
import AppKit
import XCTest
@testable import ExactKit

/// LLP 1069.010: a viewer's F key takes its window into full screen,
/// `requestFullscreen()`; a quit the app holds fades its window and takes it
/// out of full screen first, `setWindowOpacity(opacity)` and `exitFullscreen()`.
@MainActor
final class WindowCommandsMacTests: XCTestCase {
    private var window: NSWindow?
    override func tearDown() { window?.close(); window = nil }

    /// A window whose full screen is the test's: the mask flips as the toggle
    /// begins, as AppKit's does (NSWindow.h), and no Space is made.
    private final class FullScreenWindow: NSWindow {
        var fullscreen = false
        var toggles = 0
        override var styleMask: NSWindow.StyleMask {
            get { fullscreen ? super.styleMask.union(.fullScreen) : super.styleMask }
            set { super.styleMask = newValue.subtracting(.fullScreen) }
        }
        override func toggleFullScreen(_ sender: Any?) { toggles += 1; fullscreen.toggle() }
    }

    private func shown() -> NSWindow {
        let window = NSWindow(contentRect: NSRect(x: 200, y: 200, width: 320, height: 240), styleMask: [.titled, .resizable], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.orderFrontRegardless()
        self.window = window
        return window
    }

    func testAnOpacityFadesTheWindowAndARefusalLeavesIt() {
        let window = shown()
        var said: [String] = []
        XCTAssertTrue(ExactWindowCommands.perform("setWindowOpacity", [NSNumber(value: 0)], on: window) { said.append($0) })
        XCTAssertEqual(window.alphaValue, 0)
        XCTAssertTrue(window.isVisible, "an unseen window is still shown, and still hears keys")
        XCTAssertTrue(ExactWindowCommands.perform("setWindowOpacity", [NSNumber(value: 0.5)], on: window) { said.append($0) })
        XCTAssertEqual(window.alphaValue, 0.5, accuracy: 0.001)
        XCTAssertTrue(ExactWindowCommands.perform("setWindowOpacity", [NSNumber(value: 3)], on: window) { said.append($0) })
        XCTAssertEqual(window.alphaValue, 1, "clamped to 0–1")
        XCTAssertTrue(ExactWindowCommands.perform("setWindowOpacity", ["0"], on: window) { said.append($0) })
        XCTAssertEqual(window.alphaValue, 1)
        XCTAssertEqual(said, ["setWindowOpacity refused: the opacity is a number from 0 to 1"])
        XCTAssertFalse(ExactWindowCommands.perform("close", [], on: window) { said.append($0) }, "not a window command of these")
    }

    func testBoundsPlaceAnEmbeddingAppsWindow() throws {
        let window = NSWindow(contentRect: NSRect(x: 100, y: 120, width: 480, height: 300), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        defer { window.close() }
        let top = try XCTUnwrap(NSScreen.screens.first).frame.maxY
        XCTAssertTrue(ExactWindowCommands.perform("setBounds", [[96, 140, 510, 302]], on: window) { XCTFail($0) })
        waitForMainQueue()
        XCTAssertEqual(window.frame, NSRect(x: 96, y: top - 442, width: 510, height: 302))
    }

    func testFloatingAndClickThroughChangeIndependently() {
        let window = shown()
        let spaces = window.collectionBehavior
        func set(_ command: String, _ flag: Bool) {
            XCTAssertTrue(ExactWindowCommands.perform(command, [flag], on: window) { XCTFail($0) })
        }
        set("setWindowAlwaysOnTop", true)
        XCTAssertEqual(window.level, AgentLink.windowsBehind ? .agentBehind : .floating)
        set("setWindowIgnoreMouseEvents", true)
        set("setWindowAlwaysOnTop", false)
        XCTAssertEqual(window.collectionBehavior, spaces)
        XCTAssertTrue(window.ignoresMouseEvents)
        XCTAssertEqual(window.level, AgentLink.windowsBehind ? .agentBehind : .normal)
        set("setWindowIgnoreMouseEvents", false)
        XCTAssertFalse(window.ignoresMouseEvents)
    }

    func testTimedOpacityTakesMillisecondsAndCanBeReplaced() {
        let window = shown()
        func fade(_ a: CGFloat, _ ms: Double) {
            XCTAssertTrue(ExactWindowCommands.perform("setWindowOpacity", [a, ms], on: window) { XCTFail($0) })
        }
        fade(0.2, 500)
        if ExactEnv.agentFreezes || NSWorkspace.shared.accessibilityDisplayShouldReduceMotion {
            XCTAssertEqual(window.alphaValue, 0.2, accuracy: 0.001)
        } else {
            waitFor("opacity animates") { window.alphaValue < 1 }
            XCTAssertGreaterThan(window.alphaValue, 0.2)
        }
        fade(0.8, 0)
        XCTAssertEqual(window.alphaValue, 0.8, accuracy: 0.001)
    }

    func testAspectRatioConstrainsContentAndZeroClearsIt() {
        let window = shown()
        XCTAssertTrue(ExactWindowCommands.perform("setAspectRatio", [16.0 / 9.0], on: window) { XCTFail($0) })
        let ratio = window.contentAspectRatio
        XCTAssertEqual(ratio.width / ratio.height, 16 / 9, accuracy: 0.00001)
        var refusal = ""
        XCTAssertTrue(ExactWindowCommands.perform("setAspectRatio", [-1], on: window) { refusal = $0 })
        XCTAssertTrue(refusal.contains("setAspectRatio refused"))
        XCTAssertEqual(window.contentAspectRatio, ratio)
        XCTAssertTrue(ExactWindowCommands.perform("setAspectRatio", [0], on: window) { XCTFail($0) })
        XCTAssertEqual(window.contentResizeIncrements, NSSize(width: 1, height: 1))
        XCTAssertEqual(window.contentAspectRatio, .zero)
    }

    /// LLP 1133.025 D4: `hideWindow()` puts away the window of an app that
    /// keeps running, as the person's close does (`PageFactsMacTests` holds
    /// what the page then reads), and showing it again is a restore. Where
    /// the app would end without its window, it is refused and the window
    /// stays. Which apps keep their window is the manifest's and the status
    /// item's.
    func testHidingTheWindowKeepsItOnlyWhereTheAppKeepsRunning() {
        let window = shown()
        var said: [String] = []
        ExactWindowCommands.hide(window, keeps: false) { said.append($0) }
        XCTAssertTrue(window.isVisible, "refused: the window stays")
        XCTAssertEqual(said, ["hideWindow refused: the app ends without its window; it keeps running with host.macos.window.keepRunning or a status item placed"])

        said = []
        ExactWindowCommands.hide(window, keeps: true) { said.append($0) }
        XCTAssertEqual(said, [])
        XCTAssertFalse(window.isVisible || window.isMiniaturized, "ordered out: neither on screen nor in the Dock")
        XCTAssertTrue(PageFacts.persisted(window), "put away as a close under keepRunning puts it: pagehide, persisted")
        ExactWindowCommands.hide(window, keeps: true) { said.append($0) }
        XCTAssertEqual(said, [], "a window already away is left as it is")
        window.makeKeyAndOrderFront(nil) // bare `focus()`'s `front()`
        waitFor("the window shown again is counted a restore") { PageFacts.restores(window) > 0 }
        XCTAssertEqual(PageFacts.restores(window), 1, "shown again: pageshow, persisted")
        XCTAssertFalse(PageFacts.persisted(window))
        PageFacts.closed(window)

        let app: [String: Any] = ["ExactWindow": ["keepRunning": true]]
        let documents: [String: Any] = ["ExactWindow": ["keepRunning": true], "ExactLaunchMode": "navigate-new"]
        XCTAssertTrue(ExactDocuments.keepsWindow(main: true, placesStatusItems: false, app), "keepRunning")
        XCTAssertFalse(ExactDocuments.keepsWindow(main: false, placesStatusItems: false, app), "a window other than main closes")
        XCTAssertTrue(ExactDocuments.keepsWindow(main: true, placesStatusItems: true, [:]), "a placed status item reaches the app")
        XCTAssertFalse(ExactDocuments.keepsWindow(main: true, placesStatusItems: false, [:]), "the default: the app ends with its window")
        XCTAssertFalse(ExactDocuments.keepsWindow(main: true, placesStatusItems: true, documents), "a document's window closes as a document")
    }

    func testLeavingFullScreenLeavesAWindowThatIsNotFullScreenAsItIs() {
        let window = shown()
        let frame = window.frame
        XCTAssertTrue(ExactWindowCommands.perform("exitFullscreen", [], on: window) { XCTFail($0) })
        RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.3))
        XCTAssertFalse(window.styleMask.contains(.fullScreen))
        XCTAssertEqual(window.frame, frame)
    }

    func testAFullScreenWindowLeavesItsSpace() throws {
        let window = shown()
        window.collectionBehavior = [.fullScreenPrimary]
        // A toggle while AppKit animates into the space is ignored, so the
        // command waits for the space to be entered.
        let entered = expectation(forNotification: NSWindow.didEnterFullScreenNotification, object: window)
        window.toggleFullScreen(nil)
        guard XCTWaiter().wait(for: [entered], timeout: 10) == .completed else { throw XCTSkip("this session gives no window a full-screen space") }
        let left = expectation(forNotification: NSWindow.didExitFullScreenNotification, object: window)
        XCTAssertTrue(ExactWindowCommands.perform("exitFullscreen", [], on: window) { XCTFail($0) })
        wait(for: [left], timeout: 10)
        XCTAssertFalse(window.styleMask.contains(.fullScreen))
    }

    /// Bare `requestFullscreen()` has AppKit begin taking the window into its
    /// full-screen space (a locked session's window server then fails it). A
    /// window AppKit keeps out of full screen, a hidden one, a minimized one
    /// and any in an accessory app are refused, each named, and left as they were.
    func testRequestingFullScreenBeginsAppKitsTransitionOrSaysWhyNot() throws {
        final class Ends: NSObject, NSWindowDelegate {
            var ended = false
            func windowDidEnterFullScreen(_ notification: Notification) { ended = true }
            func windowDidFailToEnterFullScreen(_ window: NSWindow) { ended = true }
        }
        // An XCTest process is no `.regular` app, and AppKit gives only those full screen.
        let app = NSApplication.shared, policy = app.activationPolicy()
        app.setActivationPolicy(.regular)
        defer { app.setActivationPolicy(policy) }
        let window = shown(), ends = Ends()
        window.delegate = ends
        XCTAssertTrue(ExactWindowCommands.perform("requestFullscreen", [], on: window) { XCTFail($0) })
        XCTAssertTrue(window.styleMask.contains(.fullScreen), "AppKit began the transition")
        waitFor("the transition ends") { ends.ended }
        if window.styleMask.contains(.fullScreen) {
            let left = expectation(forNotification: NSWindow.didExitFullScreenNotification, object: window)
            window.toggleFullScreen(nil)
            wait(for: [left], timeout: 10)
        }

        func made(_ style: NSWindow.StyleMask, panel: Bool = false, _ behavior: NSWindow.CollectionBehavior = []) -> NSWindow {
            let rect = NSRect(x: 200, y: 200, width: 320, height: 240)
            let made = panel ? NSPanel(contentRect: rect, styleMask: style, backing: .buffered, defer: false)
                : NSWindow(contentRect: rect, styleMask: style, backing: .buffered, defer: false)
            made.isReleasedWhenClosed = false
            made.collectionBehavior = behavior
            return made
        }
        let minimized = made([.titled, .miniaturizable, .resizable])
        minimized.orderFrontRegardless()
        minimized.miniaturize(nil)
        waitFor("the window is in the Dock") { minimized.isMiniaturized }
        let kept = "AppKit keeps this window out of full screen (its collectionBehavior or style mask)"
        let cases: [(NSWindow, String)] = [
            (made([.titled, .resizable], panel: true), kept),
            (made([.titled, .closable]), kept),
            (made([.titled, .resizable], [.fullScreenNone]), kept),
            (made([.titled, .resizable], [.fullScreenAuxiliary]), kept),
            (made([.titled, .resizable]), "the window is hidden"),
            (minimized, "the window is minimized"),
        ]
        func refused(_ window: NSWindow, _ reason: String) {
            let frame = window.frame
            var said: [String] = []
            XCTAssertTrue(ExactWindowCommands.perform("requestFullscreen", [], on: window) { said.append($0) })
            XCTAssertEqual(said, ["requestFullscreen refused: \(reason)"])
            XCTAssertFalse(window.styleMask.contains(.fullScreen), reason)
            XCTAssertEqual(window.frame, frame, reason)
        }
        for (index, (window, reason)) in cases.enumerated() {
            defer { window.close() }
            if index < 4 { window.orderFrontRegardless() }
            refused(window, reason)
        }
        app.setActivationPolicy(.accessory)
        refused(window, "the app is an accessory (a drive's or a menu-bar app), whose windows AppKit keeps out of full screen")
    }

    /// A window in full screen, or on its way there or out, stays as it is at
    /// the command that would take it there, as the web's call resolves then.
    /// AppKit ignores a toggle while it animates, so a command against the
    /// transition the window's owner holds is refused, named.
    func testFullScreenCommandsLeaveAWindowOnItsWayAndRefuseToReverseItsTransition() throws {
        let window = FullScreenWindow(contentRect: NSRect(x: 200, y: 200, width: 320, height: 240), styleMask: [.titled, .resizable], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        let session = ExactApp.shared.makeSession(label: "full-screen-commands")
        let view = ExactView(session: session)
        window.contentView = view
        defer { window.close(); session.destroy() }
        XCTAssertNil(session.boot(size: CGSize(width: 320, height: 240)).error)
        window.orderFrontRegardless()
        var said: [String] = []
        func perform(_ name: String) { XCTAssertTrue(ExactWindowCommands.perform(name, [], on: window) { said.append($0) }) }

        // AppKit can fire `windowWillEnterFullScreen` while `.fullScreen` is still clear.
        view.holdFullScreenTransition(true, entering: true)
        XCTAssertFalse(window.styleMask.contains(.fullScreen))
        perform("requestFullscreen")
        perform("exitFullscreen")
        XCTAssertEqual(window.toggles, 0, "entering before mask flip: repeated entry is a no-op and exit is refused")
        view.holdFullScreenTransition(false)

        perform("requestFullscreen")
        XCTAssertEqual(window.toggles, 1)
        view.holdFullScreenTransition(true, entering: true) // `windowWillEnterFullScreen`
        perform("requestFullscreen")
        perform("exitFullscreen")
        view.holdFullScreenTransition(false)
        perform("requestFullscreen")
        XCTAssertEqual(window.toggles, 1, "entering or in full screen, it stays")
        // AppKit can fire `windowWillExitFullScreen` while `.fullScreen` is still set.
        view.holdFullScreenTransition(true, entering: false)
        XCTAssertTrue(window.styleMask.contains(.fullScreen))
        perform("exitFullscreen")
        perform("requestFullscreen")
        XCTAssertEqual(window.toggles, 1, "leaving before mask clear: repeated exit is a no-op and entry is refused")
        view.holdFullScreenTransition(false)

        perform("exitFullscreen")
        XCTAssertEqual(window.toggles, 2)
        view.holdFullScreenTransition(true, entering: false) // `windowWillExitFullScreen`
        perform("exitFullscreen")
        perform("requestFullscreen")
        view.holdFullScreenTransition(false)
        perform("exitFullscreen")
        XCTAssertEqual(window.toggles, 2, "leaving or out of full screen, it stays")
        XCTAssertEqual(said, ["exitFullscreen refused: the window is entering full screen",
                              "exitFullscreen refused: the window is entering full screen",
                              "requestFullscreen refused: the window is leaving full screen",
                              "requestFullscreen refused: the window is leaving full screen"])
    }
}
#endif
