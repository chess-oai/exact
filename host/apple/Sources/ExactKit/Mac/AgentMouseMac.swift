// The agent's mouse buttons and wheel on AppKit (LLP 1012 §1; #107). Each
// event goes through `NSApplication.sendEvent`, as a hand's comes from the
// window server, so the app's local monitors see it before its window does.
// A right or middle button and a wheel are made as the window server makes
// them — a `CGEvent` placed in the window — so `buttonNumber` is the
// button's own (1 right, 2 middle; `NSEvent.mouseEvent` leaves both 0) and
// `locationInWindow` is the point the driver named (a window-less wheel
// read it in screen space).
#if os(macOS)
import AppKit

// A queued NSEvent can be returned through a different wrapper. The agent's
// negative event number marks this click; window and preserved CG nanoseconds
// bind the release without relying on object identity or Double round trips.
struct AgentMouseRelease {
    nonisolated(unsafe) private static var sequence: Int32 = 0
    private let number: Int
    private let window: Int
    private let timestamp: CGEventTimestamp

    static func nextEventNumber() -> Int {
        precondition(Thread.isMainThread)
        sequence = sequence == Int32.max ? 1 : sequence + 1
        return -Int(sequence)
    }
    init?(_ event: NSEvent) {
        guard event.type == .leftMouseUp, event.eventNumber < 0,
              let cg = event.cgEvent else { return nil }
        number = event.eventNumber
        window = event.windowNumber
        timestamp = cg.timestamp
    }
    func matches(_ event: NSEvent) -> Bool {
        event.type == .leftMouseUp && event.eventNumber == number
            && event.windowNumber == window && event.cgEvent?.timestamp == timestamp
    }
    func takeQueued(from app: NSApplication) -> NSEvent? {
        precondition(Thread.isMainThread)
        guard let pending = app.nextEvent(matching: .leftMouseUp, until: .distantPast,
                                          inMode: .default, dequeue: false),
              matches(pending) else { return nil }
        guard let taken = app.nextEvent(matching: .leftMouseUp, until: .distantPast,
                                        inMode: .default, dequeue: true) else { return nil }
        // Revalidate the dequeued wrapper too. If the queue changed between
        // reads, restore that event without sending a foreign release.
        guard matches(taken) else { app.postEvent(taken, atStart: true); return nil }
        return taken
    }
}

extension Agent {
    /// Parse finite `[x, y]` local `at` coordinates from a tap request.
    static func pointAt(_ req: [String: Any]) -> CGPoint? {
        guard let raw = req["at"] as? [Double], raw.count == 2, raw.allSatisfy(\.isFinite) else { return nil }
        return CGPoint(x: raw[0], y: raw[1])
    }

    /// Agent coordinates are relative to the page viewport, including a node
    /// shown in a popover or sheet. AppKit takes points in the receiving window.
    func pointerPoint(_ point: CGPoint, in window: NSWindow) -> NSPoint {
        let clip = presenter.viewport.contentView
        let pagePoint = clip.convert(NSPoint(x: point.x + clip.bounds.origin.x, y: point.y + clip.bounds.origin.y), to: nil)
        guard let page = clip.window, page !== window else { return pagePoint }
        return window.convertPoint(fromScreen: page.convertPoint(toScreen: pagePoint))
    }

    /// The modifiers a request names (`"Shift+Meta"`), as AppKit's flags;
    /// none when it names none, nil when a word is no modifier.
    static func heldModifiers(_ request: [String: Any]) -> NSEvent.ModifierFlags? {
        var flags: NSEvent.ModifierFlags = []
        for name in (request["modifiers"] as? String ?? "").split(separator: "+") {
            guard let flag = ["Shift": NSEvent.ModifierFlags.shift, "Control": .control, "Alt": .option, "Meta": .command][String(name)] else { return nil }
            flags.insert(flag)
        }
        return flags
    }

    /// Whether this build makes the events below. Each takes private API (an
    /// undocumented event field, a CoreGraphics setter outside its headers, a
    /// gesture event's raw fields), which only a development build compiles
    /// (`EXACT_INSPECT`, Package.swift; LLP 1035.003 §3). A production build
    /// makes none, and an op that needs one answers `developmentOnly`.
    #if EXACT_INSPECT
    static let privateEvents = true
    /// The event's window number: an undocumented field, as the magnify
    /// fields `tap … pinch` sets are.
    private static let windowField = CGEventField(rawValue: 51)!
    /// Where in its window an event happened, top-left origin, which
    /// `NSEvent(cgEvent:)` reads for `locationInWindow`: CoreGraphics' own
    /// setter, exported but not in its headers. Without it an event made here
    /// has no place in the window, and the request is refused.
    private static let placeInWindow: (@convention(c) (CGEvent, CGPoint) -> Void)? =
        dlsym(UnsafeMutableRawPointer(bitPattern: -2), "CGEventSetWindowLocation")
            .map { unsafeBitCast($0, to: (@convention(c) (CGEvent, CGPoint) -> Void).self) }
    #else
    static let privateEvents = false
    #endif

    /// `cg` at window point `p` of `win` (bottom-left origin, as
    /// `locationInWindow`), holding `flags`, as an `NSEvent` of that window.
    static func windowEvent(_ cg: CGEvent, at p: NSPoint, in win: NSWindow, flags: NSEvent.ModifierFlags) -> NSEvent? {
        #if EXACT_INSPECT
        guard let placeInWindow else { return nil }
        let screen = win.convertPoint(toScreen: p)
        cg.location = CGPoint(x: screen.x, y: (NSScreen.screens.first?.frame.height ?? 0) - screen.y)
        cg.setIntegerValueField(windowField, value: Int64(win.windowNumber))
        placeInWindow(cg, CGPoint(x: p.x, y: win.frame.height - p.y))
        cg.flags = CGEventFlags(rawValue: UInt64(flags.rawValue))
        return NSEvent(cgEvent: cg)
        #else
        return nil
        #endif
    }

    /// One step of a trackpad pinch at window point `p` of `win` (bottom-left
    /// origin, as `locationInWindow`): a magnify event of `delta` in `phase`
    /// (CGScrollPhase's values: began 1, changed 2, ended 4). AppKit has no
    /// public constructor for one; a gesture `CGEvent` carries the zoom in
    /// undocumented fields, placed in `win` through `windowEvent` so
    /// `event.window` and `locationInWindow` match a trackpad pinch (#2411).
    static func magnifyEvent(at p: NSPoint, in win: NSWindow, delta: Double, phase: Int64) -> NSEvent? {
        #if EXACT_INSPECT
        guard let cg = CGEvent(source: nil), let type = CGEventType(rawValue: 29) else { return nil }
        cg.type = type
        cg.setIntegerValueField(CGEventField(rawValue: 110)!, value: 8)   // gesture HID type: zoom
        cg.setDoubleValueField(CGEventField(rawValue: 113)!, value: delta)
        cg.setIntegerValueField(CGEventField(rawValue: 132)!, value: phase)
        guard let e = windowEvent(cg, at: p, in: win, flags: []), e.type == .magnify else { return nil }
        return e
        #else
        return nil
        #endif
    }

    /// One press and release of the right or middle button at `p`, the
    /// `clicks`th of a run, through the application.
    static func otherClick(_ button: CGMouseButton, at p: NSPoint, in win: NSWindow, clicks: Int, flags: NSEvent.ModifierFlags) -> Bool {
        let (down, up): (CGEventType, CGEventType) = button == .right ? (.rightMouseDown, .rightMouseUp) : (.otherMouseDown, .otherMouseUp)
        var events: [NSEvent] = []
        for (type, pressure) in [(down, 1.0), (up, 0.0)] {
            guard let cg = CGEvent(mouseEventSource: nil, mouseType: type, mouseCursorPosition: .zero, mouseButton: button) else { return false }
            cg.setIntegerValueField(.mouseEventClickState, value: Int64(clicks))
            cg.setDoubleValueField(.mouseEventPressure, value: pressure)
            guard let e = windowEvent(cg, at: p, in: win, flags: flags) else { return false }
            events.append(e)
        }
        for e in events { ExactAgentWindow.sendPointerEvent(e) }
        return true
    }

    /// A wheel's steps at `p`, through the application: the window hit-tests
    /// the point and the responder chain carries it up, as a trackpad's.
    /// CGScrollPhase: began 1, changed 2, ended 4; 0 is a phase-less wheel.
    static func wheel(_ steps: [(phase: Int64, dx: Double, dy: Double)], gesture: Bool, at p: NSPoint, in win: NSWindow, flags: NSEvent.ModifierFlags) -> Bool {
        let whole = { (d: Double) -> Int32 in Int32(min(max(d.rounded(), -1_000_000), 1_000_000)) }
        var events: [NSEvent] = []
        for (phase, dx, dy) in steps {
            guard let cg = CGEvent(scrollWheelEvent2Source: nil, units: .pixel, wheelCount: 2, wheel1: -whole(dy), wheel2: -whole(dx), wheel3: 0) else { return false }
            if gesture {
                // A trackpad's deltas are continuous; without this the
                // event reads as a wheel's notches and the phase is moot.
                cg.setIntegerValueField(.scrollWheelEventIsContinuous, value: 1)
                cg.setIntegerValueField(.scrollWheelEventScrollPhase, value: phase)
            }
            guard let e = windowEvent(cg, at: p, in: win, flags: flags) else { return false }
            events.append(e)
        }
        for e in events { NSApp.sendEvent(e) }
        return true
    }
}
#endif

#if os(macOS)
/// `tap … wheel <dx> <dy> paced`: a trackpad's fling played inside the app,
/// one event a frame at the screen's rate, with `fling`'s deltas
/// (`host/apple/wheel.swift`) but needing no Accessibility grant: the
/// finger's travel over 100 ms, then momentum from its speed, decaying by
/// 0.95 a frame until under half a point or 2 s. Each event goes on the application's queue
/// (`postEvent`), where a scroll view tracking the gesture reads it as it
/// would the window server's; AppKit runs it on the main thread, without
/// responsive scrolling's own thread. The request answers at once with the
/// gesture's length; the drive waits it out in real time (`perf frames live`).
final class PacedWheel: NSObject {
    private static var playing: PacedWheel?
    /// Events posted by every fling so far, and the display ticks that posted them (a drive reads them on its next fling).
    static var posted = 0, ticks = 0
    private let events: [NSEvent?]
    private var next = 0
    private var timer: Timer?

    private init(events: [NSEvent?]) { self.events = events }

    /// The fling's events at `p` of `win`; nil without a window point. With
    /// `plan`, several: each `[dx, dy, ms]` is a fling and the time until the
    /// next touches down, which stops what still coasts, as a finger on the
    /// pad does. One request plays them all, so nothing of the drive's runs on
    /// the main thread while they play.
    static func play(_ wheel: [Double], plan: [[Double]]? = nil, at p: NSPoint, in win: NSWindow, view: NSView) -> (events: Int, ms: Double)? {
        guard Agent.privateEvents else { return nil }
        let fps = Double(max(1, win.screen?.maximumFramesPerSecond ?? 60))
        // The deltas a finger and its momentum make, each a continuous wheel
        // event without a phase: AppKit applies one event of a phased
        // gesture that did not come through the window server and drops the
        // rest (as `gesture` notes, `AgentMac`), but scrolls by every
        // phaseless one. A scroll view's rubber band and its own momentum are
        // the phases', so neither runs here; the frames a fling costs do.
        func fling(_ dx: Double, _ dy: Double) -> [(Double, Double)] {
            var steps: [(Double, Double)] = []
            let travel = max(2, Int((0.1 * fps).rounded()))
            for _ in 0..<travel { steps.append((dx / Double(travel), dy / Double(travel))) }
            var (vx, vy) = (dx / Double(travel), dy / Double(travel))
            for _ in 0..<Int(2 * fps) {
                vx *= 0.95; vy *= 0.95
                guard max(abs(vx), abs(vy)) >= 0.5 else { break }
                steps.append((vx, vy))
            }
            return steps
        }
        // Each frame's delta; a frame between flings that nothing moves is zero, and sends nothing.
        var frames: [(Double, Double)?] = []
        let flings = plan ?? [[wheel[0], wheel[1], .infinity]]
        for (i, f) in flings.enumerated() where f.count >= 2 {
            var steps = fling(f[0], f[1]).map(Optional.some)
            if i < flings.count - 1, f.count >= 3, f[2].isFinite {
                let until = max(1, Int((f[2] / 1000 * fps).rounded()))
                steps = Array(steps.prefix(until)) + Array(repeating: nil, count: max(0, until - steps.count))
            }
            frames += steps
        }
        var events: [NSEvent?] = []
        for frame in frames {
            guard let (dx, dy) = frame else { events.append(nil); continue }
            guard let cg = CGEvent(scrollWheelEvent2Source: nil, units: .pixel, wheelCount: 2, wheel1: Int32((-dy).rounded()), wheel2: Int32((-dx).rounded()), wheel3: 0) else { return nil }
            cg.setIntegerValueField(.scrollWheelEventIsContinuous, value: 1)
            cg.setDoubleValueField(.scrollWheelEventPointDeltaAxis1, value: -dy)
            cg.setDoubleValueField(.scrollWheelEventPointDeltaAxis2, value: -dx)
            cg.setDoubleValueField(.scrollWheelEventFixedPtDeltaAxis1, value: -dy)
            cg.setDoubleValueField(.scrollWheelEventFixedPtDeltaAxis2, value: -dx)
            guard let e = Agent.windowEvent(cg, at: p, in: win, flags: []) else { return nil }
            events.append(e)
        }
        playing?.stop()
        let player = PacedWheel(events: events)
        // A timer at the screen's rate, in every run-loop mode (a scroll view
        // tracking the gesture runs the loop in its own): a trackpad's events
        // arrive at the HID's rate, not on the display's frames, and a view's
        // display link here never ticked under a drive.
        let timer = Timer(timeInterval: 1 / fps, repeats: true) { [weak player] _ in player?.tick() }
        RunLoop.main.add(timer, forMode: .common)
        player.timer = timer
        playing = player
        return (events.count, Double(events.count) * 1000 / fps)
    }

    private func tick() {
        PacedWheel.ticks += 1
        guard next < events.count else { stop(); return }
        if let event = events[next] { NSApp.postEvent(event, atStart: false); PacedWheel.posted += 1 }
        next += 1
    }

    private func stop() {
        timer?.invalidate(); timer = nil
        if PacedWheel.playing === self { PacedWheel.playing = nil }
    }
}

open class ExactAgentWindow: ExactSessionWindow, DrivenOcclusion {
    private(set) static var pointerEvent: NSEvent?

    /// An inactive process cannot make its window key. AppKit checks the target
    /// window's key state when a native table receives a primary button event.
    static func sendPointerEvent(_ event: NSEvent) {
        let previous = pointerEvent
        pointerEvent = event
        defer { pointerEvent = previous }
        NSApp.sendEvent(event)
    }

    public override var isKeyWindow: Bool { (!NSApp.isActive && self === Self.pointerEvent?.window) || super.isKeyWindow }

    /// WebKit reads this public AppKit property when deciding whether to run a
    /// page's frames and timers. At the driver's reserved level, a covered window
    /// and its sheets still have live pages; their window-server order never changes.
    public override var occlusionState: NSWindow.OcclusionState {
        drivenOcclusion(super.occlusionState)
    }

    package var physicalOcclusionState: NSWindow.OcclusionState { super.occlusionState }
}

/// A window whose covered WebKit guests can keep drawing at the driven level.
package protocol DrivenOcclusion: AnyObject {
    var physicalOcclusionState: NSWindow.OcclusionState { get }
}

extension NSWindow {
    func drivenOcclusion(_ actual: NSWindow.OcclusionState) -> NSWindow.OcclusionState {
        var parent: NSWindow = self
        while let over = parent.sheetParent { parent = over }
        guard parent.level == .agentBehind, isVisible, !isMiniaturized, !NSApp.isHidden else { return actual }
        return actual.union(.visible)
    }
}
extension Agent {
    /// Whether this process's windows sit at `NSWindow.Level.agentBehind`: a drive
    /// on the agent's clock, not activated. Under `--timing platform` the clock and
    /// presentation are the platform's, which a covered window does not get, so its
    /// window is ordered in front.
    public static let windowsBehind = ExactEnv.agentFreezes && !activated
}
#endif
