#if os(macOS)
import AppKit
import XCTest
@testable import ExactKit

/// LLP 1021 §5.1 (#2778): on macOS, a `contextmenu` action that does not call
/// `preventDefault()` on a node with no `contextPopover` passes the secondary
/// click on to the view's or responders' menu, while one that calls
/// `preventDefault()` (or names a `contextPopover`) consumes it.
final class ContextMenuPreventDefaultMacTests: XCTestCase {
    private var windows: [NSWindow] = []
    private var sessions: [ExactSession] = []

    override func tearDown() {
        windows.forEach { $0.close() }
        windows.removeAll()
        sessions.forEach { $0.destroy() }
        sessions.removeAll()
    }

    private final class SecondaryClickSink: NSResponder {
        var clicks: [NSPoint] = []
        override func rightMouseDown(with event: NSEvent) { clicks.append(event.locationInWindow) }
    }

    private func makePresenter(inSession: Bool = false) -> (Presenter, NSWindow) {
        _ = NSApplication.shared
        let session = inSession ? ExactApp.shared.makeSession(label: "contextmenu-default") : nil
        if let session { sessions.append(session) }
        let p = session?.presenter ?? Presenter()
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 500, height: 400), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = p.viewport
        windows.append(window)
        return (p, window)
    }

    private func secondaryClick(_ window: NSWindow, at point: NSPoint, control: Bool) {
        let downType: NSEvent.EventType = control ? .leftMouseDown : .rightMouseDown
        let upType: NSEvent.EventType = control ? .leftMouseUp : .rightMouseUp
        let flags: NSEvent.ModifierFlags = control ? .control : []
        func make(_ type: NSEvent.EventType) -> NSEvent {
            NSEvent.mouseEvent(with: type, location: point, modifierFlags: flags, timestamp: ProcessInfo.processInfo.systemUptime,
                               windowNumber: window.windowNumber, context: nil, eventNumber: 1, clickCount: 1,
                               pressure: type == downType ? 1 : 0)!
        }
        let up = make(upType)
        clicksArriveAsInTheKeyWindow()
        NSApp.postEvent(up, atStart: true)
        NSApp.sendEvent(make(downType))
        if NSApp.nextEvent(matching: [control ? .leftMouseUp : .rightMouseUp], until: nil, inMode: .default, dequeue: true) != nil {
            NSApp.sendEvent(up)
        }
    }

    private func turn() {
        let done = expectation(description: "next turn")
        DispatchQueue.main.async { done.fulfill() }
        wait(for: [done], timeout: 10)
    }

    /// A listening `contextmenu` action passes both right-click and Control-click
    /// on to the responder chain without firing an ancestor's `contextmenu` or
    /// `contextPopover`; calling `preventDefault()` consumes the click.
    func testListeningActionPassesToResponderWhilePreventingConsumes() throws {
        let (p, window) = makePresenter()
        defer { p.menus.reset() }
        p.apply(wireBatch([
            ["op": "create", "id": 9, "kind": "view"],
            ["op": "frame", "id": 9, "x": 0, "y": 0, "w": 500, "h": 400],
            ["op": "create", "id": 1, "kind": "view", "handlers": ["contextmenu"], "props": ["contextPopover": "m"]],
            ["op": "frame", "id": 1, "x": 10, "y": 10, "w": 220, "h": 120],
            ["op": "create", "id": 2, "kind": "view", "handlers": ["contextmenu"]],
            ["op": "frame", "id": 2, "x": 10, "y": 10, "w": 180, "h": 80],
            ["op": "create", "id": 3, "kind": "view", "props": ["popover": "auto", "id": "m", "accessibilityRole": "menu"]],
            ["op": "frame", "id": 3, "x": 0, "y": 0, "w": 160, "h": 60],
            ["op": "create", "id": 4, "kind": "button", "handlers": ["press"]],
            ["op": "frame", "id": 4, "x": 0, "y": 0, "w": 160, "h": 30],
            ["op": "create", "id": 5, "kind": "text", "props": ["text": "Outer item"]],
            ["op": "frame", "id": 5, "x": 0, "y": 0, "w": 140, "h": 20],
            ["op": "children", "id": 4, "ids": [5]], ["op": "children", "id": 3, "ids": [4]],
            ["op": "children", "id": 1, "ids": [2]], ["op": "children", "id": 9, "ids": [1, 3]],
            ["op": "roots", "ids": [9]],
        ]))
        let inner = try XCTUnwrap(p.views[2]), outerPop = try XCTUnwrap(p.views[3])
        let sink = SecondaryClickSink()
        sink.nextResponder = p.viewport.nextResponder
        p.viewport.nextResponder = sink
        defer { p.viewport.nextResponder = sink.nextResponder }
        window.orderFrontRegardless()

        var heard: [UInt32] = [], prevent = false, trackedMenus: [String] = []
        p.onClipboard = { id, kind, _ in
            guard kind == 10 else { return }
            heard.append(id)
            if prevent { p.defaultPrevented = true }
        }
        let observer = NotificationCenter.default.addObserver(forName: NSMenu.didBeginTrackingNotification, object: nil, queue: nil) { note in
            guard let menu = note.object as? NSMenu else { return }
            trackedMenus.append(menu.items.first?.title ?? "")
            RunLoop.current.perform(inModes: [.eventTracking, .default]) { menu.cancelTrackingWithoutAnimation() }
        }
        defer { NotificationCenter.default.removeObserver(observer) }

        let point = inner.convert(NSPoint(x: inner.bounds.midX, y: inner.bounds.midY), to: nil)
        for control in [false, true] {
            heard = []; sink.clicks = []; trackedMenus = []; prevent = false
            secondaryClick(window, at: point, control: control)
            turn()
            XCTAssertEqual(heard, [2], "nearest handler alone hears it (control=\(control))")
            XCTAssertEqual(sink.clicks, [point], "unprevented click reaches the responder chain (control=\(control))")
            XCTAssertEqual(trackedMenus, [], "ancestor contextPopover does not open (control=\(control))")
            XCTAssertFalse(p.menus.isOpen(outerPop))

            heard = []; sink.clicks = []; trackedMenus = []; prevent = true
            secondaryClick(window, at: point, control: control)
            turn()
            XCTAssertEqual(heard, [2], "preventing handler runs (control=\(control))")
            XCTAssertEqual(sink.clicks, [], "preventDefault consumes the click (control=\(control))")
            XCTAssertEqual(trackedMenus, [])
            XCTAssertFalse(p.menus.isOpen(outerPop))
        }
    }

    /// A listening `contextmenu` action lets the view's own `NSMenu` open on
    /// both right-click and Control-click; `preventDefault()` suppresses it.
    func testListeningActionOpensViewsMenuWhilePreventingSuppressesIt() throws {
        try XCTSkipIf(ExactEnv.agentMode, "AppKit menu tracking holds the agent")
        let (p, window) = makePresenter()
        p.apply(wireBatch([
            ["op": "create", "id": 9, "kind": "view"],
            ["op": "frame", "id": 9, "x": 0, "y": 0, "w": 500, "h": 400],
            ["op": "create", "id": 1, "kind": "view", "handlers": ["contextmenu"]],
            ["op": "frame", "id": 1, "x": 20, "y": 20, "w": 160, "h": 60],
            ["op": "children", "id": 9, "ids": [1]], ["op": "roots", "ids": [9]],
        ]))
        let target = try XCTUnwrap(p.views[1])
        let menu = NSMenu()
        menu.addItem(withTitle: "Host Action", action: nil, keyEquivalent: "")
        target.menu = menu
        window.orderFrontRegardless()

        var heard: [UInt32] = [], tracked: [String] = [], prevent = false
        p.onClipboard = { id, kind, _ in
            guard kind == 10 else { return }
            heard.append(id)
            if prevent { p.defaultPrevented = true }
        }
        let observer = NotificationCenter.default.addObserver(forName: NSMenu.didBeginTrackingNotification, object: nil, queue: nil) { note in
            guard let m = note.object as? NSMenu else { return }
            tracked.append(m.items.first?.title ?? "")
            RunLoop.current.perform(inModes: [.eventTracking, .default]) { m.cancelTrackingWithoutAnimation() }
        }
        defer { NotificationCenter.default.removeObserver(observer) }

        let point = target.convert(NSPoint(x: target.bounds.midX, y: target.bounds.midY), to: nil)
        for control in [false, true] {
            heard = []; tracked = []; prevent = false
            secondaryClick(window, at: point, control: control)
            turn()
            XCTAssertEqual(heard, [1], "listening action runs (control=\(control))")
            XCTAssertEqual(tracked, ["Host Action"], "unprevented click opens the view's menu (control=\(control))")

            heard = []; tracked = []; prevent = true
            secondaryClick(window, at: point, control: control)
            turn()
            XCTAssertEqual(heard, [1], "preventing action runs (control=\(control))")
            XCTAssertEqual(tracked, [], "preventDefault hides the view's menu (control=\(control))")
        }
    }

    /// On selectable text inside a container with a `contextmenu` handler, an
    /// unprevented secondary click still selects the word and opens AppKit's
    /// text menu, while `preventDefault()` leaves selection empty and opens no
    /// menu.
    func testListeningAncestorAllowsSelectableTextMenuWhilePreventingBlocksIt() throws {
        try XCTSkipIf(ExactEnv.agentMode, "AppKit menu tracking holds the agent")
        let (p, window) = makePresenter(inSession: true)
        p.apply(wireBatch([
            ["op": "create", "id": 9, "kind": "view"],
            ["op": "frame", "id": 9, "x": 0, "y": 0, "w": 500, "h": 400],
            ["op": "create", "id": 1, "kind": "view", "handlers": ["contextmenu"]],
            ["op": "frame", "id": 1, "x": 10, "y": 10, "w": 400, "h": 80],
            ["op": "create", "id": 2, "kind": "text", "props": ["text": "Alpha beta gamma"], "style": ["font_size": 18.0]],
            ["op": "frame", "id": 2, "x": 10, "y": 10, "w": 360, "h": 30],
            ["op": "children", "id": 1, "ids": [2]], ["op": "children", "id": 9, "ids": [1]],
            ["op": "roots", "ids": [9]],
        ]))
        p.viewport.layoutSubtreeIfNeeded()
        window.orderFrontRegardless()

        let text = try XCTUnwrap(p.views[2])
        let point = text.convert(NSPoint(x: text.contentBox().minX + 6, y: text.contentBox().midY), to: nil)
        var heard: [UInt32] = [], tracked: [String] = [], prevent = false
        p.onClipboard = { id, kind, _ in
            guard kind == 10 else { return }
            heard.append(id)
            if prevent { p.defaultPrevented = true }
        }
        let observer = NotificationCenter.default.addObserver(forName: NSMenu.didBeginTrackingNotification, object: nil, queue: nil) { note in
            guard let m = note.object as? NSMenu else { return }
            tracked.append(m.items.first?.title ?? "")
            RunLoop.current.perform(inModes: [.eventTracking, .default]) { m.cancelTrackingWithoutAnimation() }
        }
        defer { NotificationCenter.default.removeObserver(observer) }

        for control in [false, true] {
            p.selection.clear(); heard = []; tracked = []; prevent = true
            secondaryClick(window, at: point, control: control)
            turn()
            XCTAssertEqual(heard, [1])
            XCTAssertEqual(tracked, [], "preventDefault blocks the text menu (control=\(control))")
            XCTAssertEqual(p.selection.selectedText(), "", "preventDefault selects nothing (control=\(control))")

            p.selection.clear(); heard = []; tracked = []; prevent = false
            secondaryClick(window, at: point, control: control)
            turn()
            XCTAssertEqual(heard, [1])
            XCTAssertEqual(tracked, ["Look Up “Alpha”"], "unprevented click opens the text menu (control=\(control))")
            XCTAssertEqual(p.selection.selectedText(), "Alpha")
        }
    }

    /// A node that names a `contextPopover` always consumes the click and opens
    /// its popover, whether its `contextmenu` action calls `preventDefault()`
    /// or not.
    func testContextPopoverConsumesClickAndOpensRegardlessOfPreventDefault() throws {
        try XCTSkipIf(ExactEnv.agentMode, "AppKit menu tracking holds the agent")
        let (p, window) = makePresenter()
        defer { p.menus.reset() }
        p.apply(wireBatch([
            ["op": "create", "id": 9, "kind": "view"],
            ["op": "frame", "id": 9, "x": 0, "y": 0, "w": 500, "h": 400],
            ["op": "create", "id": 1, "kind": "view", "handlers": ["contextmenu"], "props": ["contextPopover": "m"]],
            ["op": "frame", "id": 1, "x": 20, "y": 20, "w": 160, "h": 60],
            ["op": "create", "id": 2, "kind": "view", "props": ["popover": "auto", "id": "m", "accessibilityRole": "menu"]],
            ["op": "frame", "id": 2, "x": 0, "y": 0, "w": 160, "h": 60],
            ["op": "create", "id": 3, "kind": "button", "handlers": ["press"]],
            ["op": "frame", "id": 3, "x": 0, "y": 0, "w": 160, "h": 30],
            ["op": "create", "id": 4, "kind": "text", "props": ["text": "Pin"]],
            ["op": "frame", "id": 4, "x": 0, "y": 0, "w": 140, "h": 20],
            ["op": "children", "id": 3, "ids": [4]], ["op": "children", "id": 2, "ids": [3]],
            ["op": "children", "id": 9, "ids": [1, 2]], ["op": "roots", "ids": [9]],
        ]))
        let source = try XCTUnwrap(p.views[1])
        let sink = SecondaryClickSink()
        sink.nextResponder = p.viewport.nextResponder
        p.viewport.nextResponder = sink
        defer { p.viewport.nextResponder = sink.nextResponder }
        window.orderFrontRegardless()

        var heard: [UInt32] = [], tracked: [String] = [], prevent = false
        p.onClipboard = { id, kind, _ in
            guard kind == 10 else { return }
            heard.append(id)
            if prevent { p.defaultPrevented = true }
        }
        let observer = NotificationCenter.default.addObserver(forName: NSMenu.didBeginTrackingNotification, object: nil, queue: nil) { note in
            guard let m = note.object as? NSMenu else { return }
            tracked.append(m.items.first?.title ?? "")
            RunLoop.current.perform(inModes: [.eventTracking, .default]) { m.cancelTrackingWithoutAnimation() }
        }
        defer { NotificationCenter.default.removeObserver(observer) }

        let point = source.convert(NSPoint(x: source.bounds.midX, y: source.bounds.midY), to: nil)
        for shouldPrevent in [false, true] {
            for control in [false, true] {
                heard = []; tracked = []; sink.clicks = []; prevent = shouldPrevent
                secondaryClick(window, at: point, control: control)
                let deadline = Date(timeIntervalSinceNow: 5)
                while tracked.isEmpty && Date() < deadline { RunLoop.main.run(mode: .default, before: Date(timeIntervalSinceNow: 0.02)) }
                turn()
                XCTAssertEqual(heard, [1])
                XCTAssertEqual(tracked, ["Pin"], "popover opens (prevent=\(shouldPrevent), control=\(control))")
                XCTAssertEqual(sink.clicks, [], "click is consumed (prevent=\(shouldPrevent), control=\(control))")
            }
        }
    }
}
#endif
