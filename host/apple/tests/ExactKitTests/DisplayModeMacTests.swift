#if os(macOS)
import AppKit
import XCTest
@testable import ExactKit
@testable import ExactNavigation
@testable import ExactVideo

final class DisplayModeMacTests: XCTestCase {
    private final class Window: NSWindow {
        var fullscreen = false
        override var styleMask: NSWindow.StyleMask {
            get { fullscreen ? super.styleMask.union(.fullScreen) : super.styleMask }
            set { super.styleMask = newValue.subtracting(.fullScreen) }
        }
    }

    private static func compile(_ source: String) throws -> Data {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }
        try source.write(to: dir.appendingPathComponent("app.contract"), atomically: true, encoding: .utf8)
        let compiler = Process()
        compiler.executableURL = URL(fileURLWithPath: try XCTUnwrap(ProcessInfo.processInfo.environment["EXACT_CONTRACT"]))
        compiler.arguments = ["build", dir.appendingPathComponent("app.contract").path, "-o", dir.appendingPathComponent("app.plan").path]
        try compiler.run(); compiler.waitUntilExit()
        XCTAssertEqual(compiler.terminationStatus, 0)
        return try Data(contentsOf: dir.appendingPathComponent("app.plan"))
    }

    /// `extra` goes in the component before its view, `column` on its column, `child` in it.
    private static func viewer(_ extra: String = "", column: String = "", child: String = "") throws -> Data {
        try compile("""
        shape Viewport
          displayMode: string
          fullscreen: bool
          width: number
          height: number
        component App
          resource viewport = exactViewport() as shape Viewport
        \(extra)
          view
            column width="100%" height="100%"\(column)
              text `${viewport.displayMode} ${viewport.fullscreen} ${viewport.width}x${viewport.height}` testId="seen"
              \(child)

        """)
    }
    private static let plan = Result { try viewer() }

    /// The reader's text, `state.device`'s display mode and full screen, and the resource's, which must agree.
    private func seen(_ session: ExactSession, file: StaticString = #filePath, line: UInt = #line) throws -> String? {
        let state = try XCTUnwrap(try JSONSerialization.jsonObject(with: Data(session.runtime.agent("{\"op\":\"state\"}").utf8)) as? [String: Any])
        let device = try XCTUnwrap(state["device"] as? [String: Any])
        let viewport = try XCTUnwrap((state["resources"] as? [String: Any])?["viewport"] as? [String: Any])
        XCTAssertEqual(device["displayMode"] as? String, viewport["displayMode"] as? String, file: file, line: line)
        XCTAssertEqual(device["fullscreen"] as? Bool, viewport["fullscreen"] as? Bool, file: file, line: line)
        return session.presenter.views.values.first { $0.props["testId"] == "seen" }?.props["text"]
    }

    /// The texts each commit gave the reader.
    private func recordCommits(_ session: ExactSession) -> () -> [String] {
        var commits: [String] = []
        session.onApplyForTests = { [weak session] batch in
            let id = session?.presenter.views.values.first { $0.props["testId"] == "seen" }?.id
            commits += batch.ops.compactMap { $0.op == .props && $0.id == id ? $0.props["text"] : nil }
        }
        return { defer { commits.removeAll() }; return commits }
    }

    private func mount(_ session: ExactSession, plan: Data) throws -> (Window, ExactView) {
        let window = Window(contentRect: NSRect(x: 100, y: 100, width: 600, height: 400), styleMask: [.titled, .closable, .resizable, .miniaturizable], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        let view = ExactView(session: session)
        window.contentView = view
        XCTAssertNil(session.boot(plan: plan, size: CGSize(width: 600, height: 400)).error)
        return (window, view)
    }

    private func screenParametersChange() {
        NotificationCenter.default.post(name: NSApplication.didChangeScreenParametersNotification, object: NSApplication.shared)
    }

    func testFullscreenNotificationsReachTheResourceAndAgentStateOfOnlyTheirWindow() throws {
        _ = NSApplication.shared
        let session = ExactApp.shared.makeSession(label: "display-mode"), other = ExactApp.shared.makeSession(label: "display-mode-other")
        let (window, view) = try mount(session, plan: try Self.plan.get())
        let (otherWindow, _) = try mount(other, plan: try Self.plan.get())
        defer { window.close(); otherWindow.close(); session.destroy(); other.destroy() }
        XCTAssertEqual(try seen(session), "standalone false 600x400")
        // Supply the window server's state and notification without a global Space transition. The
        // mask changes before `didEnter`; until then, and in a window whose delegate holds nothing,
        // a resize and an unrelated preference say nothing of full screen.
        for (notification, full) in [(NSWindow.didEnterFullScreenNotification, true), (NSWindow.didExitFullScreenNotification, false)] {
            let before = try seen(session)
            NotificationCenter.default.post(name: full ? NSWindow.willEnterFullScreenNotification : NSWindow.willExitFullScreenNotification, object: window)
            window.fullscreen = full
            screenParametersChange()
            XCTAssertEqual(try seen(session), before)
            window.setContentSize(full ? NSSize(width: 1200, height: 800) : NSSize(width: 600, height: 400))
            view.layoutSubtreeIfNeeded()
            XCTAssertEqual(try seen(session), full ? "standalone false 1200x800" : "fullscreen true 600x400")
            NotificationCenter.default.post(name: notification, object: window)
            XCTAssertEqual(try seen(session), full ? "fullscreen true 1200x800" : "standalone false 600x400")
            XCTAssertEqual(try seen(other), "standalone false 600x400")
        }
        // Another window's full screen is its own.
        otherWindow.fullscreen = true
        NotificationCenter.default.post(name: NSWindow.didEnterFullScreenNotification, object: otherWindow)
        XCTAssertEqual(try seen(other), "fullscreen true 600x400")
        XCTAssertEqual(try seen(session), "standalone false 600x400")
        // The agent substitutes this session's display mode alone, never its full screen; a later preference leaves it.
        XCTAssertNil(session.agentInstance.prefer(["media": ["display-mode": "fullscreen"]])["error"])
        XCTAssertNil(session.agentInstance.prefer(["media": ["prefers-reduced-motion": "reduce"]])["error"])
        XCTAssertEqual(try seen(session), "fullscreen false 600x400")
        XCTAssertNil(other.agentInstance.prefer(["media": ["display-mode": "standalone"]])["error"])
        XCTAssertEqual(try seen(other), "standalone true 600x400")
    }

    /// What `DocumentWindow`, the window's delegate, does: it holds the view
    /// from `windowWillEnter/ExitFullScreen` until the transition ends or
    /// fails, so the reader sees the new extent, display mode and full screen
    /// in one commit, `window-controls-overlay`'s included.
    func testAnOwnersTransitionTellsTheExtentWithTheDisplayModeInOneCommit() throws {
        _ = NSApplication.shared
        let session = ExactApp.shared.makeSession(label: "display-mode-owned")
        let (window, view) = try mount(session, plan: try Self.plan.get())
        defer { session.onApplyForTests = nil; window.close(); session.destroy() }
        view.controlsOverlay = true
        XCTAssertEqual(try seen(session), "window-controls-overlay false 600x400")
        let commits = recordCommits(session)

        view.holdFullScreenTransition(true)
        view.controlsOverlay = false // the overlay's toolbar leaves at `windowWillEnterFullScreen`
        // The owner moves the view meanwhile (a sidebar composed): it tells nothing either.
        window.contentView = NSView()
        window.contentView = view
        window.setContentSize(NSSize(width: 1200, height: 800))
        view.layoutSubtreeIfNeeded()
        window.fullscreen = true
        screenParametersChange()
        NotificationCenter.default.post(name: NSWindow.didEnterFullScreenNotification, object: window)
        XCTAssertEqual(commits(), [])
        view.holdFullScreenTransition(false)
        XCTAssertEqual(commits(), ["fullscreen true 1200x800"])

        view.holdFullScreenTransition(true)
        window.setContentSize(NSSize(width: 600, height: 400))
        view.layoutSubtreeIfNeeded()
        window.fullscreen = false
        NotificationCenter.default.post(name: NSWindow.didExitFullScreenNotification, object: window)
        view.controlsOverlay = true // and comes back at `windowDidExitFullScreen`
        XCTAssertEqual(commits(), [])
        view.holdFullScreenTransition(false)
        XCTAssertEqual(commits(), ["window-controls-overlay false 600x400"])

        // A failure releases the hold too: what changed meanwhile is told, and the window is as it was.
        view.holdFullScreenTransition(true)
        view.controlsOverlay = false
        window.setContentSize(NSSize(width: 900, height: 500))
        view.layoutSubtreeIfNeeded()
        view.controlsOverlay = true
        XCTAssertEqual(commits(), [])
        view.holdFullScreenTransition(false)
        XCTAssertEqual(commits(), ["window-controls-overlay false 900x500"])
    }

    /// A reader that refuses the full screen's extent refuses its mode with
    /// it: the preferences keep what the runtime holds, those a callback tells
    /// while the refusal's batch applies included, and the next extent tells
    /// the mode again. A handler that fails after the commit refuses nothing.
    func testARefusedExtentKeepsTheModeTheRuntimeHolds() throws {
        _ = NSApplication.shared
        let session = ExactApp.shared.makeSession(label: "display-mode-refused")
        let (window, view) = try mount(session, plan: try Self.viewer("  derive spare = 1 / (1200 - viewport.width)", child: "text `${spare}`"))
        defer { session.onApplyForTests = nil; window.close(); session.destroy() }
        window.setContentSize(NSSize(width: 1200, height: 800))
        window.fullscreen = true
        var told = false
        session.onApplyForTests = { _ in
            guard !told else { return }
            told = true
            session.tellPreferences() // as a toolbar's sync or an overlay's owner does
        }
        NotificationCenter.default.post(name: NSWindow.didEnterFullScreenNotification, object: window)
        session.onApplyForTests = nil
        XCTAssertTrue(told, "the refusal's batch applies")
        XCTAssertEqual(try seen(session), "standalone false 600x400")
        screenParametersChange()
        XCTAssertEqual(try seen(session), "standalone false 600x400")
        window.setContentSize(NSSize(width: 1250, height: 800))
        view.layoutSubtreeIfNeeded()
        XCTAssertEqual(try seen(session), "fullscreen true 1250x800")

        let handled = ExactApp.shared.makeSession(label: "display-mode-handler")
        let (handledWindow, handledView) = try mount(handled, plan: try Self.viewer("""
          state bad = 0
          action resized(w: number, h: number, r: DOMRectReadOnly)
            bad = 1 / (1200 - w)
        """, column: " resize=resized"))
        defer { handledWindow.close(); handled.destroy() }
        handledView.holdFullScreenTransition(true)
        handledWindow.setContentSize(NSSize(width: 1200, height: 800))
        handledWindow.fullscreen = true
        handledView.holdFullScreenTransition(false)
        XCTAssertEqual(try seen(handled), "fullscreen true 1200x800")
        screenParametersChange()
        XCTAssertEqual(try seen(handled), "fullscreen true 1200x800")
    }

    /// A mount's reading the runtime refuses stays owed: the next extent tells it.
    func testARefusedMountReadingGoesWithTheNextExtent() throws {
        _ = NSApplication.shared
        let window = Window(contentRect: NSRect(x: 100, y: 100, width: 600, height: 400), styleMask: [.titled, .resizable], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.fullscreen = true
        let session = ExactApp.shared.makeSession(label: "display-mode-mount-refused")
        let view = ExactView(session: session)
        defer { window.close(); session.destroy() }
        let plan = try Self.viewer("  derive spare = viewport.fullscreen ? 1 / (600 - viewport.width) : 0", child: "text `${spare}`")
        XCTAssertNil(session.boot(plan: plan, size: CGSize(width: 600, height: 400)).error)
        window.contentView = view
        view.layoutSubtreeIfNeeded()
        let extent = { "\(Int(view.bounds.width))x\(Int(view.bounds.height))" }
        XCTAssertEqual(try seen(session), "standalone false \(extent())")
        window.setContentSize(NSSize(width: 900, height: 400))
        view.layoutSubtreeIfNeeded()
        XCTAssertEqual(view.bounds.width, 900)
        XCTAssertEqual(try seen(session), "fullscreen true \(extent())")
    }

    /// A collapsed view keeps the extent the runtime has and hears its window's full screen alone.
    func testACollapsedViewHearsItsWindowsFullScreen() throws {
        _ = NSApplication.shared
        let session = ExactApp.shared.makeSession(label: "display-mode-collapsed")
        let (window, view) = try mount(session, plan: try Self.plan.get())
        defer { window.close(); session.destroy() }
        let pane = NSView(frame: NSRect(x: 0, y: 0, width: 600, height: 400))
        window.contentView = pane
        pane.addSubview(view)
        view.setFrameSize(NSSize(width: 0, height: 400))
        window.fullscreen = true
        NotificationCenter.default.post(name: NSWindow.didEnterFullScreenNotification, object: window)
        XCTAssertEqual(try seen(session), "fullscreen true 600x400")
    }

    /// The window's full screen at the extent the runtime has moves nothing
    /// else: a row sliding under its layout transition goes on sliding.
    func testTheModeAloneLeavesALayoutTransitionRunning() throws {
        _ = NSApplication.shared
        let session = ExactApp.shared.makeSession(label: "display-mode-sliding")
        let (window, _) = try mount(session, plan: try Self.viewer("  state on = false\n  action toggle\n    on = not on", child: """
        button press=toggle testId="toggle"
                text "Toggle"
              if on
                column height=64
              column height=20 testId="below" -exact-layout-transition="10s linear"
        """))
        defer { window.close(); session.destroy() }
        func node(_ testId: String) throws -> NodeView { try XCTUnwrap(session.presenter.views.values.first { $0.props["testId"] == testId }) }
        session.presenter.press(try node("toggle").id)
        let below = try node("below")
        XCTAssertNotEqual(below.layoutOffset, .zero, "the row slides")
        window.fullscreen = true
        NotificationCenter.default.post(name: NSWindow.didEnterFullScreenNotification, object: window)
        XCTAssertEqual(try seen(session), "fullscreen true 600x400")
        XCTAssertNotEqual(below.layoutOffset, .zero, "and goes on sliding")
    }

    func testMountingReadsTheWindowAndNoOtherPresentationIsTheWindowsFullScreen() throws {
        _ = NSApplication.shared
        let fullWindow = Window(contentRect: NSRect(x: 100, y: 100, width: 600, height: 400), styleMask: [.titled, .resizable], backing: .buffered, defer: false)
        fullWindow.isReleasedWhenClosed = false
        fullWindow.fullscreen = true
        let moved = ExactApp.shared.makeSession(label: "display-mode-moved")
        let movedView = ExactView(session: moved)
        defer { fullWindow.close(); moved.destroy() }
        XCTAssertNil(moved.boot(plan: try Self.plan.get(), size: CGSize(width: 600, height: 400)).error)
        XCTAssertEqual(try seen(moved), "standalone false 600x400")
        fullWindow.contentView = movedView
        XCTAssertEqual(try seen(moved)?.hasPrefix("fullscreen true "), true)
        fullWindow.contentView = nil
        XCTAssertEqual(try seen(moved)?.hasPrefix("standalone false "), true)

        // A full-screen route, a video's own window and a picture-in-picture window leave it false.
        let routed = ExactApp.shared.makeSession(label: "display-mode-route")
        let (window, _) = try mount(routed, plan: try Self.compile("""
        shape Viewport
          displayMode: string
          fullscreen: bool
          width: number
          height: number
        routes nav
          home "/"
            viewer "/viewer"
        component App
          resource viewport = exactViewport() as shape Viewport
          action openViewer
            nav = push(nav, "/viewer")
          view
            main navigationKey=`${top(nav).id}` width="100%" height="100%"
              text `${viewport.displayMode} ${viewport.fullscreen} ${viewport.width}x${viewport.height}` testId="seen"
              for e in stack(nav) key=e.id
                if e.name == "viewer"
                  column navigationKey=`${e.id}` navigationPresentation="fullscreen" position="absolute" inset=0 testId="route-viewer"
                    text "Viewer"
                else
                  column navigationKey=`${e.id}` position="absolute" inset=0
                    button press=openViewer testId="open-viewer"
                      text "Open"

        """))
        let videoWindow = Window(contentRect: NSRect(x: 140, y: 140, width: 640, height: 360), styleMask: [.titled, .resizable], backing: .buffered, defer: false)
        videoWindow.isReleasedWhenClosed = false
        let pip = PictureInPictureWindow(panel: false, title: "Preview", width: nil, height: nil) { _ in }
        defer { pip.close(); videoWindow.close(); window.close(); routed.destroy() }
        routed.presenter.press(try XCTUnwrap(routed.presenter.views.values.first { $0.props["testId"] == "open-viewer" }).id)
        XCTAssertNotNil(routed.presenter.views.values.first { $0.props["testId"] == "route-viewer" })
        videoWindow.fullscreen = true
        NotificationCenter.default.post(name: NSWindow.didEnterFullScreenNotification, object: videoWindow)
        pip.panel.orderFrontRegardless()
        XCTAssertEqual(try seen(routed), "standalone false 600x400")
    }

    /// A refused full-screen transition keeps the refused extent pending until
    /// the runtime accepts it: returning to windowed mode at that same size
    /// commits the size instead of leaving the reader at the earlier extent.
    func testARefusedTransitionKeepsTheExtentPendingUntilAccepted() throws {
        _ = NSApplication.shared
        let session = ExactApp.shared.makeSession(label: "display-mode-refused-extent")
        let plan = try Self.viewer("  derive spare = viewport.fullscreen ? 1 / (1200 - viewport.width) : 0", child: "text `${spare}`")
        let (window, view) = try mount(session, plan: plan)
        defer { window.close(); session.destroy() }
        view.layoutSubtreeIfNeeded()
        XCTAssertEqual(try seen(session), "standalone false 600x400")

        // Entering full screen at 1200×800 is refused as a pair.
        view.holdFullScreenTransition(true)
        window.setContentSize(NSSize(width: 1200, height: 800))
        view.layoutSubtreeIfNeeded()
        window.fullscreen = true
        NotificationCenter.default.post(name: NSWindow.didEnterFullScreenNotification, object: window)
        view.holdFullScreenTransition(false)
        XCTAssertEqual(try seen(session), "standalone false 600x400")

        // Leaving full screen at that same 1200×800 now accepts the extent.
        view.holdFullScreenTransition(true)
        window.fullscreen = false
        NotificationCenter.default.post(name: NSWindow.didExitFullScreenNotification, object: window)
        view.holdFullScreenTransition(false)
        view.layoutSubtreeIfNeeded()
        XCTAssertEqual(try seen(session), "standalone false 1200x800")

        // Symmetric check: a refused windowed resize stays pending and commits when full screen accepts it.
        let windowed = ExactApp.shared.makeSession(label: "display-mode-refused-windowed")
        let windowedPlan = try Self.viewer("  derive spare = viewport.fullscreen ? 0 : 1 / (1200 - viewport.width)", child: "text `${spare}`")
        let (window2, view2) = try mount(windowed, plan: windowedPlan)
        defer { window2.close(); windowed.destroy() }
        view2.layoutSubtreeIfNeeded()
        window2.setContentSize(NSSize(width: 1200, height: 800))
        view2.layoutSubtreeIfNeeded()
        XCTAssertEqual(try seen(windowed), "standalone false 600x400")
        window2.fullscreen = true
        NotificationCenter.default.post(name: NSWindow.didEnterFullScreenNotification, object: window2)
        XCTAssertEqual(try seen(windowed), "fullscreen true 1200x800")
    }

    /// Changing only the title-bar overlay uses the full-screen state cached at
    /// mount and transition completion, never resampling a mid-transition mask.
    func testRemovingTheOverlayDuringWillEnterDoesNotReportFullscreenEarly() throws {
        _ = NSApplication.shared
        let session = ExactApp.shared.makeSession(label: "display-mode-overlay-early")
        let (window, view) = try mount(session, plan: try Self.plan.get())
        defer { window.close(); session.destroy() }
        view.controlsOverlay = true
        XCTAssertEqual(try seen(session), "window-controls-overlay false 600x400")

        NotificationCenter.default.post(name: NSWindow.willEnterFullScreenNotification, object: window)
        window.fullscreen = true
        view.controlsOverlay = false
        XCTAssertEqual(try seen(session), "standalone false 600x400")
        screenParametersChange()
        view.layoutSubtreeIfNeeded()
        XCTAssertEqual(try seen(session), "standalone false 600x400")

        NotificationCenter.default.post(name: NSWindow.didEnterFullScreenNotification, object: window)
        XCTAssertEqual(try seen(session), "fullscreen true 600x400")

        NotificationCenter.default.post(name: NSWindow.willExitFullScreenNotification, object: window)
        window.fullscreen = false
        view.controlsOverlay = true
        XCTAssertEqual(try seen(session), "fullscreen true 600x400")

        NotificationCenter.default.post(name: NSWindow.didExitFullScreenNotification, object: window)
        XCTAssertEqual(try seen(session), "window-controls-overlay false 600x400")
    }

    /// Nothing boots over the running runner while the window's full-screen transition is held: a fresh
    /// boot and the person's own replacement wait for its end and a host's `apply` refuses. Each then lays
    /// out after the window's size and mode commit, the window's span kept beside a sidebar's column.
    func testABootOverTheRunningPlanWaitsOutAHeldTransition() throws {
        _ = NSApplication.shared
        let app = ExactApp.shared
        // The app's selected generation, cleared so `reload` boots the baked plan afresh, and put back after
        let previous = app.lastPlan.map { ExactGeneration(plan: $0, assets: app.resolver, token: app.selectedToken, module: app.lastModule) }
        let unselect = {
            guard let plan = app.lastPlan else { return }
            app.installInitial(ExactGeneration(plan: plan, assets: app.resolver, token: 754))
            XCTAssertTrue(app.fallBackFromInitial(reason: "a test of the baked plan"))
        }
        unselect()
        let session = app.makeSession(label: "display-mode-boot-held")
        let window = Window(contentRect: NSRect(x: 100, y: 100, width: 1200, height: 400), styleMask: [.titled, .closable, .resizable, .miniaturizable], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        let span = try XCTUnwrap(window.contentView)
        let view = ExactView(session: session)
        view.frame = NSRect(x: 0, y: 0, width: 600, height: 400) // a sidebar's column
        span.addSubview(view)
        view.windowSpan = span
        XCTAssertNil(session.boot(plan: try Self.plan.get(), size: CGSize(width: 600, height: 400)).error)
        defer {
            window.close(); session.destroy()
            if let previous { app.installInitial(previous) } else { unselect() }
        }
        view.layoutSubtreeIfNeeded()
        XCTAssertEqual(try seen(session), "standalone false 1200x400")
        // A transition the window's owner holds, to `size` with the column at `column`, `during` before its end
        func transition(full: Bool, size: NSSize, column: NSSize, during: () throws -> Void) rethrows {
            view.holdFullScreenTransition(true)
            window.setContentSize(size)
            view.setFrameSize(column)
            view.layoutSubtreeIfNeeded()
            try during()
            window.fullscreen = full
            NotificationCenter.default.post(name: full ? NSWindow.didEnterFullScreenNotification : NSWindow.didExitFullScreenNotification, object: window)
            view.holdFullScreenTransition(false)
        }

        try transition(full: true, size: NSSize(width: 1440, height: 900), column: NSSize(width: 720, height: 900)) {
            XCTAssertTrue(session.reload().pending)
            XCTAssertEqual(try seen(session), "standalone false 1200x400")
        }
        XCTAssertEqual(try seen(session), "fullscreen true 1440x900")
        waitFor("the fresh boot") { !session.presenter.views.values.contains { $0.props["testId"] == "seen" } }
        let state = try XCTUnwrap(try JSONSerialization.jsonObject(with: Data(session.runtime.agent("{\"op\":\"state\"}").utf8)) as? [String: Any])
        XCTAssertEqual((state["device"] as? [String: Any])?["fullscreen"] as? Bool, true)

        let replacement = try Self.compile("""
        shape Viewport
          displayMode: string
          fullscreen: bool
          width: number
          height: number
        component App
          resource viewport = exactViewport() as shape Viewport
          view
            column width="100%" height="100%"
              text `v2 ${viewport.displayMode} ${viewport.fullscreen} ${viewport.width}x${viewport.height}` testId="seen"

        """)
        var finished: ReplacementCompletion?
        transition(full: false, size: NSSize(width: 1200, height: 400), column: NSSize(width: 600, height: 400)) {
            XCTAssertFalse(session.apply(replacement))
            let reload = app.applyTogether(replacement, label: "reload", resolver: app.resolver, token: 0, now: true, commit: { true }, finished: { finished = $0 })
            XCTAssertEqual(reload, .held("full screen"))
        }
        waitFor("the held replacement") { finished != nil }
        XCTAssertEqual(finished, .applied)
        view.layoutSubtreeIfNeeded()
        XCTAssertEqual(try seen(session), "v2 standalone false 1200x400")
    }

    /// After the runtime refused the window's full screen, a replacement lays out at the extent the runtime
    /// holds, whatever size it is asked for, and the window's size and mode then reach it together.
    func testAReplacementAfterARefusedFullScreenStartsFromTheRuntimesExtent() throws {
        _ = NSApplication.shared
        let session = ExactApp.shared.makeSession(label: "display-mode-refused-replacement")
        let (window, view) = try mount(session, plan: try Self.viewer("  derive spare = viewport.fullscreen ? 1 / (1200 - viewport.width) : 0", child: "text `${spare}`"))
        defer { window.close(); session.destroy() }
        view.holdFullScreenTransition(true)
        window.setContentSize(NSSize(width: 1200, height: 800))
        window.fullscreen = true
        view.holdFullScreenTransition(false)
        XCTAssertEqual(try seen(session), "standalone false 600x400")

        XCTAssertEqual(session.targetViewportSize(CGSize(width: 1200, height: 800)), CGSize(width: 600, height: 400))
        XCTAssertTrue(session.apply(try Self.viewer("  derive spare = viewport.fullscreen ? 0 : 1 / (1200 - viewport.width)", child: "text `${spare}`")))
        view.layoutSubtreeIfNeeded()
        XCTAssertEqual(try seen(session), "fullscreen true 1200x800")
    }

    /// After a refused full-screen transition beside a sidebar, a replacement receives both the
    /// committed layout size (600×400 pane) and the committed window span (1200×400 window),
    /// then accepts the pending full-screen transition together on the next layout.
    func testAReplacementAfterARefusedFullScreenPreservesLayoutSizeAndWindowSpan() throws {
        _ = NSApplication.shared
        let session = ExactApp.shared.makeSession(label: "display-mode-refused-sidebar-span")
        let window = Window(contentRect: NSRect(x: 100, y: 100, width: 1200, height: 400), styleMask: [.titled, .closable, .resizable, .miniaturizable], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        let span = try XCTUnwrap(window.contentView)
        let view = ExactView(session: session)
        view.frame = NSRect(x: 0, y: 0, width: 600, height: 400)
        span.addSubview(view)
        view.windowSpan = span
        let livePlan = try Self.viewer(
            "  derive spare = viewport.fullscreen ? 1 / (1440 - viewport.width) : 0",
            column: " overflow=\"hidden\" testId=\"pane\"",
            child: "box width=\"100vw\" height=10 testId=\"span\"\n              text `${spare}`"
        )
        XCTAssertNil(session.boot(plan: livePlan, size: CGSize(width: 600, height: 400)).error)
        defer { window.close(); session.destroy() }
        view.layoutSubtreeIfNeeded()
        XCTAssertEqual(try seen(session), "standalone false 1200x400")
        let frameWidth = { (testId: String) -> CGFloat? in
            session.presenter.views.values.first { $0.props["testId"] == testId }?.frame.width
        }
        XCTAssertEqual(frameWidth("pane"), 600)
        XCTAssertEqual(frameWidth("span"), 1200)

        // Refuse entering full screen at 1440×900 (720×900 sidebar pane).
        view.holdFullScreenTransition(true)
        window.setContentSize(NSSize(width: 1440, height: 900))
        view.setFrameSize(NSSize(width: 720, height: 900))
        view.layoutSubtreeIfNeeded()
        window.fullscreen = true
        NotificationCenter.default.post(name: NSWindow.didEnterFullScreenNotification, object: window)
        view.holdFullScreenTransition(false)
        XCTAssertEqual(try seen(session), "standalone false 1200x400")

        // Valid at windowed 1200 (fails at 600 and at windowed 1440) and at full-screen 1440.
        let replacement = try Self.viewer(
            "  derive spare = viewport.fullscreen ? 1 / (viewport.width - 1200) : 1 / (600 - viewport.width) + 1 / (1440 - viewport.width)",
            column: " overflow=\"hidden\" testId=\"pane\"",
            child: "box width=\"100vw\" height=10 testId=\"span\"\n              text `${spare}`"
        )
        XCTAssertTrue(session.apply(replacement))
        XCTAssertEqual(try seen(session), "standalone false 1200x400")
        XCTAssertEqual(frameWidth("pane"), 600)
        XCTAssertEqual(frameWidth("span"), 1200)

        view.layoutSubtreeIfNeeded()
        XCTAssertEqual(try seen(session), "fullscreen true 1440x900")
        XCTAssertEqual(frameWidth("pane"), 720)
        XCTAssertEqual(frameWidth("span"), 1440)
    }

    /// Public `boot(plan:size:)` and `resize(_:)` enforce a held full-screen transition so neither
    /// leaks an intermediate unconfirmed extent before the transition confirms.
    func testBootPlanAndResizeRespectAHoldDuringFullScreenTransition() throws {
        _ = NSApplication.shared
        let replacement = try Self.compile("""
        shape Viewport
          displayMode: string
          fullscreen: bool
          width: number
          height: number
        component App
          resource viewport = exactViewport() as shape Viewport
          view
            column width="100%" height="100%"
              text `v2 ${viewport.displayMode} ${viewport.fullscreen} ${viewport.width}x${viewport.height}` testId="seen"

        """)

        // 1. `boot(plan:size:)` waits until the transition ends instead of leaking `1200x800, fullscreen=false`.
        let booted = ExactApp.shared.makeSession(label: "display-mode-boot-plan-hold")
        let (window1, view1) = try mount(booted, plan: try Self.plan.get())
        defer { booted.onApplyForTests = nil; window1.close(); booted.destroy() }
        view1.layoutSubtreeIfNeeded()
        let bootCommits = recordCommits(booted)
        view1.holdFullScreenTransition(true)
        window1.setContentSize(NSSize(width: 1200, height: 800))
        view1.layoutSubtreeIfNeeded()
        let held = booted.boot(plan: replacement, size: CGSize(width: 1200, height: 800))
        XCTAssertTrue(held.pending)
        XCTAssertEqual(bootCommits(), [])
        XCTAssertEqual(try seen(booted), "standalone false 600x400")
        window1.fullscreen = true
        NotificationCenter.default.post(name: NSWindow.didEnterFullScreenNotification, object: window1)
        view1.holdFullScreenTransition(false)
        XCTAssertEqual(bootCommits(), ["fullscreen true 1200x800"])
        waitFor("the held boot(plan:size:)") { (try? self.seen(booted)) == "v2 fullscreen true 1200x800" }
        XCTAssertEqual(try seen(booted), "v2 fullscreen true 1200x800")

        // 2. `resize(_:)` is held during the transition instead of leaking `600x800, fullscreen=false`.
        let resized = ExactApp.shared.makeSession(label: "display-mode-resize-hold")
        let (window2, view2) = try mount(resized, plan: try Self.plan.get())
        defer { resized.onApplyForTests = nil; window2.close(); resized.destroy() }
        view2.layoutSubtreeIfNeeded()
        let resizeCommits = recordCommits(resized)
        view2.holdFullScreenTransition(true)
        window2.setContentSize(NSSize(width: 1200, height: 800))
        resized.resize(CGSize(width: 1200, height: 800))
        XCTAssertEqual(resizeCommits(), [])
        XCTAssertEqual(try seen(resized), "standalone false 600x400")
        window2.fullscreen = true
        NotificationCenter.default.post(name: NSWindow.didEnterFullScreenNotification, object: window2)
        view2.holdFullScreenTransition(false)
        XCTAssertEqual(resizeCommits(), ["fullscreen true 1200x800"])
        XCTAssertEqual(try seen(resized), "fullscreen true 1200x800")
    }

    /// A `boot(size:)` queued during a full-screen transition resolves the post-transition extent
    /// when it resumes, for both selected and baked plans, rather than reusing the stale animation size.
    func testAHeldBootReloadResolvesThePostTransitionExtent() throws {
        _ = NSApplication.shared
        let app = ExactApp.shared
        let previous = app.lastPlan.map { ExactGeneration(plan: $0, assets: app.resolver, token: app.selectedToken, module: app.lastModule) }
        let unselect = {
            guard let plan = app.lastPlan else { return }
            app.installInitial(ExactGeneration(plan: plan, assets: app.resolver, token: 755))
            XCTAssertTrue(app.fallBackFromInitial(reason: "a test of the held boot extent"))
        }
        defer {
            if let previous { app.installInitial(previous) } else { unselect() }
        }

        // 1. Selected plan: valid at windowed 600×400 and full-screen 1200×800, invalid at full-screen 600×400.
        unselect()
        let selectedPlan = try Self.viewer("  derive spare = viewport.fullscreen ? 1 / (600 - viewport.width) : 0", child: "text `${spare}`")
        app.installInitial(ExactGeneration(plan: selectedPlan, assets: app.resolver, token: 0))
        let selectedSession = app.makeSession(label: "display-mode-held-selected-extent")
        let selectedWindow = Window(contentRect: NSRect(x: 100, y: 100, width: 600, height: 400), styleMask: [.titled, .closable, .resizable, .miniaturizable], backing: .buffered, defer: false)
        selectedWindow.isReleasedWhenClosed = false
        let selectedView = ExactView(session: selectedSession)
        selectedWindow.contentView = selectedView
        XCTAssertNil(selectedSession.boot(size: CGSize(width: 600, height: 400)).error)
        selectedView.layoutSubtreeIfNeeded()
        XCTAssertEqual(try seen(selectedSession), "standalone false 600x400")
        let selectedBefore = selectedSession.generation

        selectedView.holdFullScreenTransition(true)
        XCTAssertTrue(selectedSession.boot(size: CGSize(width: 600, height: 400)).pending)
        selectedWindow.setContentSize(NSSize(width: 1200, height: 800))
        selectedView.layoutSubtreeIfNeeded()
        selectedWindow.fullscreen = true
        NotificationCenter.default.post(name: NSWindow.didEnterFullScreenNotification, object: selectedWindow)
        selectedView.holdFullScreenTransition(false)
        XCTAssertEqual(try seen(selectedSession), "fullscreen true 1200x800")
        waitFor("the held selected boot(size:) reload") { selectedSession.generation > selectedBefore }
        XCTAssertEqual(try seen(selectedSession), "fullscreen true 1200x800")
        XCTAssertEqual(selectedSession.committedViewportSize, CGSize(width: 1200, height: 800))
        selectedWindow.close(); selectedSession.destroy()

        // 2. Baked plan: a held `boot(size: 600x400)` resumes at the post-transition 1200×800 extent.
        unselect()
        let bakedSession = app.makeSession(label: "display-mode-held-baked-extent")
        let (bakedWindow, bakedView) = try mount(bakedSession, plan: try Self.plan.get())
        defer { bakedSession.onApplyForTests = nil; bakedWindow.close(); bakedSession.destroy() }
        bakedView.layoutSubtreeIfNeeded()
        let bakedBefore = bakedSession.generation
        var bootedSize: CGSize?
        bakedView.holdFullScreenTransition(true)
        XCTAssertTrue(bakedSession.boot(size: CGSize(width: 600, height: 400)).pending)
        bakedWindow.setContentSize(NSSize(width: 1200, height: 800))
        bakedView.layoutSubtreeIfNeeded()
        bakedWindow.fullscreen = true
        NotificationCenter.default.post(name: NSWindow.didEnterFullScreenNotification, object: bakedWindow)
        bakedView.holdFullScreenTransition(false)
        XCTAssertEqual(try seen(bakedSession), "fullscreen true 1200x800")
        bakedSession.onApplyForTests = { [weak bakedSession] _ in
            guard let bakedSession, bakedSession.generation > bakedBefore, bootedSize == nil else { return }
            bootedSize = bakedSession.committedViewportSize
        }
        waitFor("the held baked boot(size:) reload") { bootedSize != nil }
        XCTAssertEqual(bootedSize, CGSize(width: 1200, height: 800))

        // 3. Explicit `boot(plan:size:)` queued with stale 600×400 also resolves the post-transition 1200×800 extent.
        let explicitSession = app.makeSession(label: "display-mode-held-plan-extent")
        let (explicitWindow, explicitView) = try mount(explicitSession, plan: try Self.plan.get())
        defer { explicitWindow.close(); explicitSession.destroy() }
        explicitView.layoutSubtreeIfNeeded()
        let explicitBefore = explicitSession.generation
        explicitView.holdFullScreenTransition(true)
        XCTAssertTrue(explicitSession.boot(plan: selectedPlan, size: CGSize(width: 600, height: 400)).pending)
        explicitWindow.setContentSize(NSSize(width: 1200, height: 800))
        explicitView.layoutSubtreeIfNeeded()
        explicitWindow.fullscreen = true
        NotificationCenter.default.post(name: NSWindow.didEnterFullScreenNotification, object: explicitWindow)
        explicitView.holdFullScreenTransition(false)
        waitFor("the held boot(plan:size:) reload") { explicitSession.generation > explicitBefore }
        XCTAssertEqual(try seen(explicitSession), "fullscreen true 1200x800")
        XCTAssertEqual(explicitSession.committedViewportSize, CGSize(width: 1200, height: 800))
    }

    /// Preparing a replacement with a viewport reader while windowed, entering
    /// full screen on a readerless live plan, then committing must discard the
    /// stale candidate so re-preparation renders full screen on its first batch.
    func testAPreparedReplacementDoesNotReverseAConfirmedFullscreenReport() throws {
        _ = NSApplication.shared
        let readerless = try Self.compile("component App\n  view\n    text \"live\"\n")
        let session = ExactApp.shared.makeSession(label: "display-mode-prepared")
        let (window, _) = try mount(session, plan: readerless)
        defer { window.close(); session.destroy() }
        let deviceFullscreen = { () throws -> Bool? in
            let state = try XCTUnwrap(try JSONSerialization.jsonObject(with: Data(session.runtime.agent("{\"op\":\"state\"}").utf8)) as? [String: Any])
            return (state["device"] as? [String: Any])?["fullscreen"] as? Bool
        }
        XCTAssertEqual(try deviceFullscreen(), false)

        let replacement = try Self.plan.get()
        let stale = try XCTUnwrap(session.prepare(replacement, resolver: ExactApp.shared.resolver))
        window.fullscreen = true
        NotificationCenter.default.post(name: NSWindow.didEnterFullScreenNotification, object: window)
        XCTAssertEqual(try deviceFullscreen(), true)

        XCTAssertNil(session.commit(stale))
        XCTAssertTrue(session.modulePending)
        XCTAssertEqual(try deviceFullscreen(), true)

        let fresh = try XCTUnwrap(session.prepare(replacement, resolver: ExactApp.shared.resolver))
        let batch = try XCTUnwrap(session.commit(fresh))
        session.presentCommitted(batch, label: "test")
        XCTAssertEqual(try seen(session), "fullscreen true 600x400")
    }

    /// Holding window reports across `DocumentWindow.compose()` reparenting keeps `fullscreen == true`
    /// while installing or dismantling a sidebar in the same fullscreen window, while a permanent detach
    /// (inside or outside the hold) still reports `false`.
    func testReparentingForASidebarInFullScreenKeepsFullscreenTrue() throws {
        _ = NSApplication.shared
        let session = ExactApp.shared.makeSession(label: "display-mode-reparent-sidebar")
        let window = Window(contentRect: NSRect(x: 100, y: 100, width: 1200, height: 400), styleMask: [.titled, .closable, .resizable, .miniaturizable, .fullSizeContentView], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        let view = ExactView(session: session)
        window.contentView = view
        XCTAssertNil(session.boot(plan: try Self.plan.get(), size: CGSize(width: 1200, height: 400)).error)
        defer { session.onApplyForTests = nil; window.close(); session.destroy() }
        window.fullscreen = true
        NotificationCenter.default.post(name: NSWindow.didEnterFullScreenNotification, object: window)
        XCTAssertEqual(try seen(session), "fullscreen true 1200x400")

        let commits = recordCommits(session)
        let split: ExactSidebarController = view.holdWindowReport {
            window.contentView = NSView()
            let controller = ExactSidebarController(view: view, autosaveName: nil, minimumPageWidth: 320, sidebar: true)
            controller.install(in: window)
            window.layoutIfNeeded()
            return controller
        }
        XCTAssertFalse(commits().contains { $0.contains("false") }, "reparenting inside a fullscreen window must not report fullscreen=false")
        XCTAssertEqual(try seen(session)?.hasPrefix("fullscreen true "), true)

        // Dismantling the sidebar back to the window's content view also keeps `fullscreen == true`.
        view.holdWindowReport {
            split.release()
            window.contentViewController = nil
            window.contentView = view
            window.layoutIfNeeded()
        }
        XCTAssertFalse(commits().contains { $0.contains("false") }, "removing a sidebar inside a fullscreen window must not report fullscreen=false")
        XCTAssertEqual(try seen(session), "fullscreen true 1200x400")

        // Nested inside a full-screen transition hold, reparenting does not prematurely end the hold.
        view.holdFullScreenTransition(true)
        window.fullscreen = false
        view.holdWindowReport {
            window.contentView = NSView()
            window.contentView = view
        }
        XCTAssertEqual(commits(), [])
        XCTAssertEqual(try seen(session), "fullscreen true 1200x400")
        window.fullscreen = true
        view.holdFullScreenTransition(false)
        XCTAssertEqual(try seen(session), "fullscreen true 1200x400")

        // A permanent detach inside `holdWindowReport` still samples `window == nil` on exit and reports `false`.
        view.holdWindowReport {
            window.contentView = nil
        }
        XCTAssertEqual(try seen(session)?.hasPrefix("standalone false "), true)

        // Reattach and permanently detach outside `holdWindowReport`: reports `false` immediately.
        window.contentView = view
        XCTAssertEqual(try seen(session)?.hasPrefix("fullscreen true "), true)
        window.contentView = nil
        XCTAssertEqual(try seen(session)?.hasPrefix("standalone false "), true)
    }

    /// Calling `resize(_:)` while a window mode report is pending after a refusal routes through the
    /// view's combined size, window span and mode report so a second refusal preserves all three.
    func testResizeWhileModeIsPendingPreservesRefusedSizeSpanAndMode() throws {
        _ = NSApplication.shared
        let session = ExactApp.shared.makeSession(label: "display-mode-resize-pending")
        let (window, view) = try mount(session, plan: try Self.viewer("  derive spare = viewport.fullscreen ? 1 / (1200 - viewport.width) : 0", child: "text `${spare}`"))
        defer { window.close(); session.destroy() }
        view.layoutSubtreeIfNeeded()
        XCTAssertEqual(try seen(session), "standalone false 600x400")

        view.holdFullScreenTransition(true)
        window.setContentSize(NSSize(width: 1200, height: 800))
        view.layoutSubtreeIfNeeded()
        window.fullscreen = true
        NotificationCenter.default.post(name: NSWindow.didEnterFullScreenNotification, object: window)
        view.holdFullScreenTransition(false)
        XCTAssertEqual(try seen(session), "standalone false 600x400")
        XCTAssertEqual(session.committedViewportSize, CGSize(width: 600, height: 400))

        session.resize(CGSize(width: 1200, height: 800))
        XCTAssertEqual(try seen(session), "standalone false 600x400")
        XCTAssertEqual(session.committedViewportSize, CGSize(width: 600, height: 400))

        window.setContentSize(NSSize(width: 1250, height: 800))
        session.resize(CGSize(width: 1250, height: 800))
        XCTAssertEqual(try seen(session), "fullscreen true 1250x800")
        XCTAssertEqual(session.committedViewportSize, CGSize(width: 1250, height: 800))

        // Sidebar case: layout size (600x400), window span (1200x400) and mode (standalone false) all survive a second refusal.
        let sideSession = ExactApp.shared.makeSession(label: "display-mode-resize-pending-sidebar")
        let sideWindow = Window(contentRect: NSRect(x: 100, y: 100, width: 1200, height: 400), styleMask: [.titled, .closable, .resizable, .miniaturizable], backing: .buffered, defer: false)
        sideWindow.isReleasedWhenClosed = false
        let span = try XCTUnwrap(sideWindow.contentView)
        let sideView = ExactView(session: sideSession)
        sideView.frame = NSRect(x: 0, y: 0, width: 600, height: 400)
        span.addSubview(sideView)
        sideView.windowSpan = span
        let sidePlan = try Self.viewer("  derive spare = viewport.fullscreen ? 1 / (1440 - viewport.width) : 0", child: "text `${spare}`")
        XCTAssertNil(sideSession.boot(plan: sidePlan, size: CGSize(width: 600, height: 400)).error)
        defer { sideWindow.close(); sideSession.destroy() }
        sideView.layoutSubtreeIfNeeded()
        XCTAssertEqual(try seen(sideSession), "standalone false 1200x400")

        sideView.holdFullScreenTransition(true)
        sideWindow.setContentSize(NSSize(width: 1440, height: 900))
        sideView.setFrameSize(NSSize(width: 720, height: 900))
        sideView.layoutSubtreeIfNeeded()
        sideWindow.fullscreen = true
        NotificationCenter.default.post(name: NSWindow.didEnterFullScreenNotification, object: sideWindow)
        sideView.holdFullScreenTransition(false)
        XCTAssertEqual(try seen(sideSession), "standalone false 1200x400")

        sideSession.resize(CGSize(width: 720, height: 900))
        XCTAssertEqual(try seen(sideSession), "standalone false 1200x400")
        XCTAssertEqual(sideSession.committedViewportSize, CGSize(width: 600, height: 400))
    }

    /// `didExitFullScreen` reaching the view before the delegate releases the hold leaves insets for
    /// the confirmed window report, and a refused inset report does not advance `presenter.insets`.
    func testInsetsWaitForHeldFullScreenTransitionAndAdvanceOnlyOnAcceptance() throws {
        _ = NSApplication.shared
        let insetPlan = try Self.compile("""
        shape Viewport
          displayMode: string
          fullscreen: bool
          width: number
          height: number
          safeAreaTop: number
        component App
          resource viewport = exactViewport() as shape Viewport
          derive spare = viewport.fullscreen ? 1 / (25 - viewport.safeAreaTop) : 0
          view
            column viewport-fit="cover" width="100%" height="100%"
              text `${viewport.displayMode} ${viewport.fullscreen} ${viewport.width}x${viewport.height} ${viewport.safeAreaTop}` testId="seen"
              text `${spare}`

        """)
        let session = ExactApp.shared.makeSession(label: "display-mode-insets-held")
        let window = Window(contentRect: NSRect(x: 100, y: 100, width: 1200, height: 800), styleMask: [.resizable], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.fullscreen = true
        let view = ExactView(session: session)
        window.contentView = view
        XCTAssertNil(session.boot(plan: insetPlan, size: CGSize(width: 1200, height: 800)).error)
        defer { session.onApplyForTests = nil; window.close(); session.destroy() }
        view.layoutSubtreeIfNeeded()
        XCTAssertEqual(try seen(session), "fullscreen true 1200x800 0")

        // 1. `didExitFullScreen` arrives before `holdFullScreenTransition(false)`: insets wait and commit with exit.
        let commits = recordCommits(session)
        view.holdFullScreenTransition(true)
        window.setContentSize(NSSize(width: 600, height: 400))
        view.additionalSafeAreaInsets = NSEdgeInsets(top: 25, left: 0, bottom: 0, right: 0)
        window.fullscreen = false
        NotificationCenter.default.post(name: NSWindow.didExitFullScreenNotification, object: window)
        XCTAssertEqual(commits(), [])
        view.holdFullScreenTransition(false)
        XCTAssertEqual(commits(), ["standalone false 600x400 25"])
        XCTAssertEqual(try seen(session), "standalone false 600x400 25")
        XCTAssertEqual(session.presenter.insets.top, 25)

        // 2. A refused inset report outside a hold does not advance `presenter.insets`, so exiting fullscreen delivers it.
        let refusedSession = ExactApp.shared.makeSession(label: "display-mode-insets-refused")
        let refusedWindow = Window(contentRect: NSRect(x: 100, y: 100, width: 1200, height: 800), styleMask: [.resizable], backing: .buffered, defer: false)
        refusedWindow.isReleasedWhenClosed = false
        refusedWindow.fullscreen = true
        let refusedView = ExactView(session: refusedSession)
        refusedWindow.contentView = refusedView
        XCTAssertNil(refusedSession.boot(plan: insetPlan, size: CGSize(width: 1200, height: 800)).error)
        defer { refusedWindow.close(); refusedSession.destroy() }
        refusedView.layoutSubtreeIfNeeded()
        XCTAssertEqual(try seen(refusedSession), "fullscreen true 1200x800 0")

        refusedView.additionalSafeAreaInsets = NSEdgeInsets(top: 25, left: 0, bottom: 0, right: 0)
        refusedView.syncInsets()
        XCTAssertEqual(refusedSession.presenter.insets.top, 0, "a refused inset report must not advance presenter.insets")
        XCTAssertEqual(try seen(refusedSession), "fullscreen true 1200x800 0")

        refusedWindow.fullscreen = false
        NotificationCenter.default.post(name: NSWindow.didExitFullScreenNotification, object: refusedWindow)
        refusedView.layoutSubtreeIfNeeded()
        XCTAssertEqual(try seen(refusedSession), "standalone false 1200x800 25")
        XCTAssertEqual(refusedSession.presenter.insets.top, 25)
    }

    /// An explicit `boot(plan:size:)` requested while a delivery update is held on full screen stays
    /// retained for that session so withdrawing the update still boots the explicit plan.
    func testExplicitBootPlanSurvivesAHeldDeliveryUpdateBeingWithdrawn() throws {
        _ = NSApplication.shared
        let app = ExactApp.shared
        let session = app.makeSession(label: "display-mode-explicit-boot-withdrawn-update")
        let (window, view) = try mount(session, plan: try Self.plan.get())
        defer { window.close(); session.destroy() }
        view.layoutSubtreeIfNeeded()

        let producer = NSObject()
        let updatePlan = try Self.compile("""
        shape Viewport
          displayMode: string
          fullscreen: bool
          width: number
          height: number
        component App
          resource viewport = exactViewport() as shape Viewport
          view
            column width="100%" height="100%"
              text `update ${viewport.displayMode} ${viewport.fullscreen} ${viewport.width}x${viewport.height}` testId="seen"

        """)
        let explicitPlan = try Self.compile("""
        shape Viewport
          displayMode: string
          fullscreen: bool
          width: number
          height: number
        component App
          resource viewport = exactViewport() as shape Viewport
          view
            column width="100%" height="100%"
              text `explicit ${viewport.displayMode} ${viewport.fullscreen} ${viewport.width}x${viewport.height}` testId="seen"

        """)
        let before = session.generation
        view.holdFullScreenTransition(true)
        let heldUpdate = app.applyTogether(updatePlan, label: "update", resolver: app.resolver, token: 42, producer: producer, commit: { true })
        XCTAssertEqual(heldUpdate, .held("full screen"))
        XCTAssertTrue(app.replacements.holdsUpdate)

        let supersededBoot = session.boot(plan: try Self.plan.get(), size: CGSize(width: 600, height: 400))
        XCTAssertTrue(supersededBoot.pending)
        let heldBoot = session.boot(plan: explicitPlan, size: CGSize(width: 600, height: 400))
        XCTAssertTrue(heldBoot.pending)
        XCTAssertTrue(app.replacements.holdsUpdate, "an explicit boot must not supersede a held delivery update")

        window.setContentSize(NSSize(width: 1200, height: 800))
        view.layoutSubtreeIfNeeded()
        window.fullscreen = true
        NotificationCenter.default.post(name: NSWindow.didEnterFullScreenNotification, object: window)
        app.replacements.withdraw(producer, "disconnected")
        XCTAssertFalse(app.replacements.holdsUpdate)
        view.holdFullScreenTransition(false)

        waitFor("the retained explicit boot(plan:size:)") { session.generation > before }
        XCTAssertEqual(try seen(session), "explicit fullscreen true 1200x800")
        XCTAssertEqual(session.committedViewportSize, CGSize(width: 1200, height: 800))
    }

    /// A selected-plan `boot(size:)` held during an ordinary presentation batch (with no full-screen
    /// transition) preserves the caller's explicit size instead of replacing it with the view's.
    func testSelectedPlanBootHeldByPresentationPreservesExplicitSize() throws {
        _ = NSApplication.shared
        let app = ExactApp.shared
        let previous = app.lastPlan.map { ExactGeneration(plan: $0, assets: app.resolver, token: app.selectedToken, module: app.lastModule) }
        let unselect = {
            guard let plan = app.lastPlan else { return }
            app.installInitial(ExactGeneration(plan: plan, assets: app.resolver, token: 756))
            XCTAssertTrue(app.fallBackFromInitial(reason: "a test of presentation-held selected boot size"))
        }
        defer {
            if let previous { app.installInitial(previous) } else { unselect() }
        }
        unselect()
        let selectedPlan = try Self.viewer("  state count = 0\n  action bump\n    count = count + 1", child: "button press=bump testId=\"bump\"\n                text `${count}`")
        app.installInitial(ExactGeneration(plan: selectedPlan, assets: app.resolver, token: 0))
        let session = app.makeSession(label: "display-mode-presentation-size")
        let window = Window(contentRect: NSRect(x: 100, y: 100, width: 600, height: 400), styleMask: [.titled, .closable, .resizable, .miniaturizable], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        let view = ExactView(session: session)
        window.contentView = view
        XCTAssertNil(session.boot(size: CGSize(width: 600, height: 400)).error)
        defer { session.onApplyForTests = nil; window.close(); session.destroy() }
        view.layoutSubtreeIfNeeded()
        XCTAssertEqual(try seen(session), "standalone false 600x400")

        let before = session.generation
        var requested = false
        var heldBatch: Batch?
        var bootedSize: CGSize?
        var bootedText: String?
        session.onApplyForTests = { [weak session] batch in
            guard let session else { return }
            if !requested {
                requested = true
                heldBatch = session.boot(size: CGSize(width: 800, height: 600))
                return
            }
            if session.generation > before, bootedSize == nil {
                bootedSize = session.committedViewportSize
                bootedText = batch.ops.compactMap { $0.op == .props && $0.props["testId"] == "seen" ? $0.props["text"] : nil }.last
                    ?? batch.ops.compactMap { $0.op == .props && ($0.props["text"]?.hasPrefix("standalone ") == true) ? $0.props["text"] : nil }.last
            }
        }
        let bump = try XCTUnwrap(session.presenter.views.values.first { $0.props["testId"] == "bump" })
        session.presenter.press(bump.id)
        XCTAssertEqual(heldBatch?.pending, true)
        waitFor("the presentation-held selected boot(size:)") { bootedSize != nil }
        XCTAssertEqual(bootedSize, CGSize(width: 800, height: 600))
        XCTAssertEqual(bootedText, "standalone false 800x600")
    }

    /// A delivery update waiting on `"requests"` neither spins the main loop nor starves a
    /// session's queued explicit `boot(plan:size:)` once full screen settles.
    func testDeliveryUpdateWaitingOnRequestsDoesNotStarveOrSpinAnExplicitBoot() throws {
        _ = NSApplication.shared
        let app = ExactApp.shared
        let session = app.makeSession(label: "display-mode-requests-starve")
        let (window, view) = try mount(session, plan: try Self.plan.get())
        defer { window.close(); session.destroy() }
        view.layoutSubtreeIfNeeded()

        let producer = NSObject()
        var updateAttempts = 0
        let held = app.replacements.submit(token: 42, producer: producer, attempt: {
            updateAttempts += 1
            return .held("requests")
        }, finished: { _ in })
        defer { app.replacements.withdraw(producer, "test ended") }
        XCTAssertEqual(held, .held("requests"))
        XCTAssertEqual(updateAttempts, 1)

        let explicitPlan = try Self.compile("""
        shape Viewport
          displayMode: string
          fullscreen: bool
          width: number
          height: number
        component App
          resource viewport = exactViewport() as shape Viewport
          view
            column width="100%" height="100%"
              text `explicit ${viewport.displayMode} ${viewport.fullscreen} ${viewport.width}x${viewport.height}` testId="seen"

        """)
        let before = session.generation
        view.holdFullScreenTransition(true)
        XCTAssertTrue(session.boot(plan: explicitPlan, size: CGSize(width: 600, height: 400)).pending)
        window.setContentSize(NSSize(width: 1200, height: 800))
        view.layoutSubtreeIfNeeded()
        window.fullscreen = true
        NotificationCenter.default.post(name: NSWindow.didEnterFullScreenNotification, object: window)
        view.holdFullScreenTransition(false)

        waitFor("the explicit boot runs while the update waits on requests", cap: 3) { session.generation > before }
        XCTAssertEqual(try seen(session), "explicit fullscreen true 1200x800")
        XCTAssertTrue(app.replacements.holdsUpdate)

        // Let the new runner's data activation, deferred layout/inset notices, and queued
        // retry turn settle before verifying that the requests-held update stays quiet.
        view.layoutSubtreeIfNeeded()
        window.displayIfNeeded()
        if session.firstDrawMs == nil { session.drawReceipt().drawn() }
        waitFor("the booted session's activation settles") {
            session.dataActivated && !session.activationInFlight && !session.ownerInFlight && !app.replacements.retryPending
        }
        waitForMainQueue()
        waitFor("deferred notices settle") { !session.ownerInFlight && !app.replacements.retryPending }
        let settledAttempts = updateAttempts
        var directBootRan = false
        app.replacements.submitSessionBoot(for: session, attempt: {
            directBootRan = true
            return .applied
        }, finished: { _ in })
        waitFor("a ready session boot runs without waking the requests-held update") { directBootRan }
        waitForMainQueue()
        XCTAssertEqual(updateAttempts, settledAttempts, "a ready session boot must not wake or spin a requests-held update")
        for _ in 0..<8 {
            RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.005))
        }
        XCTAssertEqual(updateAttempts, settledAttempts, "a requests-held update must stay quiet after settling")
        XCTAssertLessThanOrEqual(updateAttempts, 8, "the update must not spin while the explicit boot runs")
    }

    /// Newer submissions and immediate boots/applies supersede any pending deferred `boot(plan:size:)`
    /// for that session so the stale plan never overwrites the newer one.
    func testNewerSubmissionsAndImmediateBootsSupersedeAQueuedExplicitBoot() throws {
        _ = NSApplication.shared
        let app = ExactApp.shared
        let tagged: (String) throws -> Data = { tag in
            try Self.compile("""
            shape Viewport
              displayMode: string
              fullscreen: bool
              width: number
              height: number
            component App
              resource viewport = exactViewport() as shape Viewport
              view
                column width="100%" height="100%"
                  text `\(tag) ${viewport.displayMode} ${viewport.fullscreen} ${viewport.width}x${viewport.height}` testId="seen"

            """)
        }
        let planA = try tagged("planA")
        let planB = try tagged("planB")
        let previous = app.lastPlan.map { ExactGeneration(plan: $0, assets: app.resolver, token: app.selectedToken, module: app.lastModule) }
        let unselect = {
            guard let plan = app.lastPlan else { return }
            app.installInitial(ExactGeneration(plan: plan, assets: app.resolver, token: 757))
            XCTAssertTrue(app.fallBackFromInitial(reason: "restore selected generation"))
        }
        defer {
            if let previous { app.installInitial(previous) } else { unselect() }
        }

        // 1. A newer submission during full screen supersedes an earlier queued `boot(plan:)`.
        let s1 = app.makeSession(label: "display-mode-supersede-submit")
        let (w1, v1) = try mount(s1, plan: try Self.plan.get())
        defer { w1.close(); s1.destroy() }
        v1.layoutSubtreeIfNeeded()
        v1.holdFullScreenTransition(true)
        XCTAssertTrue(s1.boot(plan: planA, size: CGSize(width: 600, height: 400)).pending)
        var updateDone: ReplacementCompletion?
        XCTAssertEqual(app.applyTogether(planB, label: "update", resolver: app.resolver, token: 0, identity: "dev-gen-B", commit: { true }, finished: { updateDone = $0 }), .held("full screen"))
        v1.holdFullScreenTransition(false)
        waitFor("the newer submission applies") { updateDone != nil }
        XCTAssertEqual(updateDone, .applied)
        for _ in 0..<5 { RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.005)) }
        XCTAssertEqual(try seen(s1), "planB standalone false 600x400")
        XCTAssertEqual(app.devGeneration, "dev-gen-B")
        w1.close(); s1.destroy()
        unselect()

        // 2. An immediate `boot(plan: B)` after releasing full screen (before the next run-loop turn) supersedes queued `planA`.
        let s2 = app.makeSession(label: "display-mode-supersede-boot")
        let (w2, v2) = try mount(s2, plan: try Self.plan.get())
        defer { w2.close(); s2.destroy() }
        v2.layoutSubtreeIfNeeded()
        v2.holdFullScreenTransition(true)
        XCTAssertTrue(s2.boot(plan: planA, size: CGSize(width: 600, height: 400)).pending)
        v2.holdFullScreenTransition(false)
        XCTAssertNil(s2.boot(plan: planB, size: CGSize(width: 600, height: 400)).error)
        for _ in 0..<5 { RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.005)) }
        XCTAssertEqual(try seen(s2), "planB standalone false 600x400")

        // 3. An immediate `session.apply(planB)` after releasing full screen supersedes queued `planA`.
        let s3 = app.makeSession(label: "display-mode-supersede-apply")
        let (w3, v3) = try mount(s3, plan: try Self.plan.get())
        defer { w3.close(); s3.destroy() }
        v3.layoutSubtreeIfNeeded()
        v3.holdFullScreenTransition(true)
        XCTAssertTrue(s3.boot(plan: planA, size: CGSize(width: 600, height: 400)).pending)
        v3.holdFullScreenTransition(false)
        XCTAssertTrue(s3.apply(planB))
        for _ in 0..<5 { RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.005)) }
        XCTAssertEqual(try seen(s3), "planB standalone false 600x400")
    }

    /// With no selected plan, a baked `boot(size:)` queued during a held delivery update stays
    /// retained if the update is withdrawn, and is superseded if the update applies.
    func testBakedBootReloadSurvivesWithdrawnUpdateAndIsSupersededByAppliedUpdate() throws {
        _ = NSApplication.shared
        let app = ExactApp.shared
        let previous = app.lastPlan.map { ExactGeneration(plan: $0, assets: app.resolver, token: app.selectedToken, module: app.lastModule) }
        let unselect = {
            guard let plan = app.lastPlan else { return }
            app.installInitial(ExactGeneration(plan: plan, assets: app.resolver, token: 758))
            XCTAssertTrue(app.fallBackFromInitial(reason: "test baked reload under held update"))
        }
        defer {
            if let previous { app.installInitial(previous) } else { unselect() }
        }
        unselect()

        let updatePlan = try Self.compile("""
        shape Viewport
          displayMode: string
          fullscreen: bool
          width: number
          height: number
        component App
          resource viewport = exactViewport() as shape Viewport
          view
            column width="100%" height="100%"
              text `update ${viewport.displayMode} ${viewport.fullscreen} ${viewport.width}x${viewport.height}` testId="seen"

        """)

        // 1. Update withdrawn: retained baked reload runs once the transition ends.
        let s1 = app.makeSession(label: "display-mode-baked-withdrawn-update")
        let (w1, v1) = try mount(s1, plan: try Self.plan.get())
        defer { w1.close(); s1.destroy() }
        v1.layoutSubtreeIfNeeded()
        let before1 = s1.generation
        let producer1 = NSObject()
        v1.holdFullScreenTransition(true)
        XCTAssertEqual(app.applyTogether(updatePlan, label: "update", resolver: app.resolver, token: 42, producer: producer1, commit: { true }), .held("full screen"))
        XCTAssertTrue(s1.boot(size: CGSize(width: 600, height: 400)).pending)
        XCTAssertTrue(app.replacements.holdsUpdate)
        w1.setContentSize(NSSize(width: 1200, height: 800))
        v1.layoutSubtreeIfNeeded()
        w1.fullscreen = true
        NotificationCenter.default.post(name: NSWindow.didEnterFullScreenNotification, object: w1)
        app.replacements.withdraw(producer1, "disconnected")
        v1.holdFullScreenTransition(false)
        waitFor("the retained baked reload runs after update withdrawal", cap: 3) { s1.generation > before1 }
        XCTAssertEqual(s1.committedViewportSize, CGSize(width: 1200, height: 800))
        w1.close(); s1.destroy()

        // 2. Update applied: successful delivery update supersedes the waiting baked reload.
        unselect()
        let s2 = app.makeSession(label: "display-mode-baked-applied-update")
        let (w2, v2) = try mount(s2, plan: try Self.plan.get())
        defer { w2.close(); s2.destroy() }
        v2.layoutSubtreeIfNeeded()
        var done2: ReplacementCompletion?
        v2.holdFullScreenTransition(true)
        let held2 = app.replacements.submit(token: 43, attempt: {
            app.commitTogether(updatePlan, label: "update", resolver: app.resolver, token: 0, identity: "gen-43", module: nil, letGo: false, heldFields: { _ in }, commit: { true })
        }, finished: { done2 = $0 })
        XCTAssertEqual(held2, .held("full screen"))
        XCTAssertTrue(app.replacements.holdsUpdate)
        XCTAssertTrue(s2.boot(size: CGSize(width: 600, height: 400)).pending)
        w2.setContentSize(NSSize(width: 1200, height: 800))
        v2.layoutSubtreeIfNeeded()
        w2.fullscreen = true
        NotificationCenter.default.post(name: NSWindow.didEnterFullScreenNotification, object: w2)
        v2.holdFullScreenTransition(false)
        waitFor("the delivery update applies") { done2 != nil }
        XCTAssertEqual(done2, .applied)
        for _ in 0..<5 { RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.005)) }
        XCTAssertEqual(try seen(s2), "update fullscreen true 1200x800")
        XCTAssertEqual(app.devGeneration, "gen-43")
    }

    /// A full-screen transition in Window A does not block `sessionB.apply(plan)` in a settled Window B,
    /// while an app-wide replacement still waits for Window A.
    func testFullScreenTransitionInOneWindowDoesNotBlockApplyInAnotherWindow() throws {
        _ = NSApplication.shared
        let app = ExactApp.shared
        let sA = app.makeSession(label: "display-mode-win-a")
        let sB = app.makeSession(label: "display-mode-win-b")
        let (wA, vA) = try mount(sA, plan: try Self.plan.get())
        let (wB, vB) = try mount(sB, plan: try Self.plan.get())
        vA.layoutSubtreeIfNeeded(); vB.layoutSubtreeIfNeeded()

        let planB = try Self.compile("""
        shape Viewport
          displayMode: string
          fullscreen: bool
          width: number
          height: number
        component App
          resource viewport = exactViewport() as shape Viewport
          view
            column width="100%" height="100%"
              text `vB ${viewport.displayMode} ${viewport.fullscreen}` testId="seen"

        """)
        let planAll = try Self.compile("""
        shape Viewport
          displayMode: string
          fullscreen: bool
          width: number
          height: number
        component App
          resource viewport = exactViewport() as shape Viewport
          view
            column width="100%" height="100%"
              text `vAll ${viewport.displayMode} ${viewport.fullscreen}` testId="seen"

        """)
        let previous = app.lastPlan.map { ExactGeneration(plan: $0, assets: app.resolver, token: app.selectedToken, module: app.lastModule) }
        let unselect = {
            guard let plan = app.lastPlan else { return }
            app.installInitial(ExactGeneration(plan: plan, assets: app.resolver, token: 759))
            XCTAssertTrue(app.fallBackFromInitial(reason: "restore selected generation"))
        }
        defer {
            wA.close(); wB.close(); sA.destroy(); sB.destroy()
            if let previous { app.installInitial(previous) } else { unselect() }
        }

        vA.holdFullScreenTransition(true)
        XCTAssertFalse(sA.apply(planB), "Window A itself is in a full-screen transition")
        XCTAssertTrue(sB.apply(planB), "Window B is settled and must not be blocked by Window A's transition")
        XCTAssertEqual(try seen(sB), "vB standalone false")
        XCTAssertEqual(try seen(sA), "standalone false 600x400")

        // An app-wide replacement still waits for Window A.
        XCTAssertEqual(app.apply(planAll), .held("full screen"))
        vA.holdFullScreenTransition(false)
        waitFor("the app-wide replacement applies after Window A settles") { (try? self.seen(sA)) == "vAll standalone false" }
        XCTAssertEqual(try seen(sB), "vAll standalone false")
    }

    /// A refused full-screen transition keeps the windowed `titlebarArea` until the transition is accepted.
    func testRefusedFullScreenTransitionPreservesTitlebarAreaUntilAccepted() throws {
        _ = NSApplication.shared
        let plan = try Self.compile("""
        shape Viewport
          displayMode: string
          fullscreen: bool
          width: number
          height: number
        component App
          resource viewport = exactViewport() as shape Viewport
          derive spare = viewport.fullscreen ? 1 / (1200 - viewport.width) : 0
          view
            column viewport-fit="cover" width="100%" height="100%"
              box height="env(titlebar-area-height)" testId="bar"
              text `${viewport.displayMode} ${viewport.fullscreen} ${viewport.width}x${viewport.height}` testId="seen"
              text `${spare}`

        """)
        let session = ExactApp.shared.makeSession(label: "display-mode-refused-titlebar")
        let window = Window(contentRect: NSRect(x: 100, y: 100, width: 600, height: 400),
                            styleMask: [.titled, .closable, .resizable, .miniaturizable, .fullSizeContentView],
                            backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.titlebarAppearsTransparent = true
        let view = ExactView(session: session)
        view.controlsOverlay = true
        window.contentView = view
        XCTAssertNil(session.boot(plan: plan, size: CGSize(width: 600, height: 400)).error)
        defer { window.close(); session.destroy() }
        view.layoutSubtreeIfNeeded()
        view.syncInsets()

        let windowedArea = try XCTUnwrap(session.presenter.titlebarArea)
        XCTAssertGreaterThan(windowedArea[3], 0, "titled full-size-content window starts with non-zero titlebarArea")
        let barHeight = { () -> CGFloat? in
            session.presenter.views.values.first { $0.props["testId"] == "bar" }?.frame.height
        }
        XCTAssertEqual(try XCTUnwrap(barHeight()), windowedArea[3], accuracy: 0.5)

        // Enter full screen at 1200×800, which the plan refuses.
        view.holdFullScreenTransition(true)
        window.setContentSize(NSSize(width: 1200, height: 800))
        view.layoutSubtreeIfNeeded()
        window.fullscreen = true
        NotificationCenter.default.post(name: NSWindow.didEnterFullScreenNotification, object: window)
        view.holdFullScreenTransition(false)
        XCTAssertEqual(try seen(session), "window-controls-overlay false 600x400")
        XCTAssertTrue(view.modePending)
        XCTAssertEqual(session.presenter.titlebarArea, windowedArea, "refused full-screen transition must not zero titlebarArea")
        XCTAssertEqual(try XCTUnwrap(barHeight()), windowedArea[3], accuracy: 0.5)

        // Follow-up inset/layout ticks while still refused must also preserve windowed titlebarArea.
        view.syncInsets()
        view.layoutSubtreeIfNeeded()
        XCTAssertEqual(session.presenter.titlebarArea, windowedArea)
        XCTAssertEqual(try XCTUnwrap(barHeight()), windowedArea[3], accuracy: 0.5)

        // Once full screen is accepted at 1250×800, titlebarArea advances to zero together with fullscreen=true.
        window.setContentSize(NSSize(width: 1250, height: 800))
        view.layoutSubtreeIfNeeded()
        XCTAssertEqual(try seen(session), "fullscreen true 1250x800")
        XCTAssertFalse(view.modePending)
        XCTAssertEqual(session.presenter.titlebarArea, [0, 0, 0, 0])
        XCTAssertEqual(try XCTUnwrap(barHeight()), 0, accuracy: 0.5)
    }

    /// An embedded view with `windowSpan` primes that span before booting so
    /// viewport units (`50vw`, `100vw`) and `exactViewport()` resolve against
    /// the window span on the very first batch rather than the pane width.
    func testEmbeddedViewBootsWithWindowSpanOnFirstBatch() throws {
        _ = NSApplication.shared
        let session = ExactApp.shared.makeSession(label: "display-mode-embedded-span-boot")
        let window = Window(contentRect: NSRect(x: 100, y: 100, width: 1200, height: 400), styleMask: [.titled, .closable, .resizable, .miniaturizable], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        let span = try XCTUnwrap(window.contentView)
        defer { window.close(); session.destroy() }
        // Fails boot if the first batch sees the 600 pt pane width instead of the 1200 pt window span.
        session.launchPlan = try Self.viewer(
            "  derive spanCheck = 1 / (viewport.width - 600)",
            column: " overflow=\"hidden\" testId=\"pane\"",
            child: "box width=\"50vw\" height=20 testId=\"half\"\n              box width=\"100vw\" height=20 testId=\"full\"\n              text `${spanCheck}`"
        )
        var firstBatchWidths: [String: CGFloat]?
        session.onApplyForTests = { [weak session] _ in
            guard firstBatchWidths == nil, let views = session?.presenter.views.values else { return }
            let widths = Dictionary(uniqueKeysWithValues: views.compactMap { v in
                v.props["testId"].map { ($0, v.frame.width) }
            })
            if widths["half"] != nil { firstBatchWidths = widths }
        }
        let view = ExactView(session: session)
        view.windowSpan = span
        span.addSubview(view)
        view.frame = NSRect(x: 0, y: 0, width: 600, height: 400)
        view.layoutSubtreeIfNeeded()
        XCTAssertTrue(session.booted)
        XCTAssertNil(session.bootError)
        XCTAssertEqual(firstBatchWidths?["pane"], 600, "pane keeps its own layout width on the first batch")
        XCTAssertEqual(firstBatchWidths?["half"], 600, "50vw resolves against the 1200 pt windowSpan on the first batch")
        XCTAssertEqual(firstBatchWidths?["full"], 1200, "100vw resolves against the 1200 pt windowSpan on the first batch")
        XCTAssertEqual(try seen(session), "standalone false 1200x400")
    }
}
#endif
