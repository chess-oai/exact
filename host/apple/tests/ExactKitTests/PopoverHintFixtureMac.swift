#if os(macOS)
import AppKit
import XCTest
@testable import ExactKit

/// The page the `popover="hint"` tests share (LLP 1021 D2, #3617): `auto`, `hint`, `manual` and computed
/// popovers, menus and an alert-shaped hint, in a window the test case closes as it tears down.
protocol PopoverHintFixture: XCTestCase {
    var windows: [NSWindow] { get set }
}

extension PopoverHintFixture {
    /// The page in a new window, in `p` (a session's, for the agent).
    func fixture(painted: Bool = true, presenter p: Presenter = Presenter()) -> (Presenter, NSWindow) {
        _ = NSApplication.shared
        p.menus.painted = painted
        p.dialogs.painted = true
        let w = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 520, height: 360),
                         styleMask: [.titled, .closable], backing: .buffered, defer: false)
        w.isReleasedWhenClosed = false
        w.contentView = p.viewport
        p.viewport.frame = NSRect(x: 0, y: 0, width: 520, height: 360)
        w.orderFront(nil)
        windows.append(w)
        func mk(_ id: Int, _ kind: String, _ props: [String: String] = [:], _ handlers: [String] = []) -> [String: Any] {
            var op: [String: Any] = ["op": "create", "id": id, "kind": kind, "props": props]
            if !handlers.isEmpty { op["handlers"] = handlers }
            return op
        }
        func fr(_ id: Int, _ x: Int, _ y: Int, _ w: Int, _ h: Int) -> [String: Any] {
            ["op": "frame", "id": id, "x": x, "y": y, "w": w, "h": h]
        }
        func ch(_ id: Int, _ ids: [Int]) -> [String: Any] { ["op": "children", "id": id, "ids": ids] }
        p.apply(batchFixture(ops: [
            mk(1, "view"),
            mk(2, "button", ["id": "panel-btn", "popovertarget": "panel"]),
            mk(3, "view", ["id": "panel", "popover": "auto"]),
            mk(4, "button", ["id": "inside-btn"]),
            mk(28, "text", ["text": "Panel"]),
            mk(5, "button", ["id": "save", "accessibilityLabel": "Save"]),
            mk(6, "view", ["id": "tip", "popover": "hint", "accessibilityRole": "tooltip"]),
            mk(7, "text", ["text": "Save the draft"]),
            mk(15, "button", ["id": "in-tip-btn"]),
            mk(8, "view", ["id": "tip2", "popover": "HINT", "accessibilityRole": "tooltip"]),
            mk(9, "text", ["text": "Second tip"]),
            mk(10, "view", ["id": "panel2", "popover": "auto"]),
            mk(11, "text", ["text": "Second panel"]),
            mk(12, "view", ["id": "bogus", "popover": "bogus"]),
            mk(13, "text", ["text": "Bogus"]),
            mk(14, "button", ["id": "esc-btn", "accessibilityKeyShortcuts": "Escape"], ["press"]),
            mk(16, "view", ["id": "hint-menu", "popover": "hint", "accessibilityRole": "menu"]),
            mk(17, "button", ["id": "hint-menu-row", "popovertarget": "hint-menu", "popovertargetaction": "hide"], ["press"]),
            mk(18, "text", ["text": "Row"]),
            mk(19, "view", ["id": "hint-alert", "popover": "hint", "accessibilityRole": "alertdialog"]),
            mk(20, "text", ["text": "Confirm?"]),
            mk(21, "button", ["popovertarget": "hint-alert", "popovertargetaction": "hide"], ["press"]),
            mk(22, "button", ["popovertarget": "hint-alert", "popovertargetaction": "hide"]),
            mk(23, "button", ["id": "menu-btn", "popovertarget": "menu"]),
            mk(24, "view", ["id": "menu", "popover": "auto", "accessibilityRole": "menu"]),
            mk(25, "button", ["popovertarget": "menu", "popovertargetaction": "hide"], ["press"]),
            mk(26, "text", ["text": "Copy"]),
            mk(27, "view", ["id": "outside"]),
            mk(29, "view", ["id": "m", "popover": "manual"]),
            mk(30, "button", ["id": "in-m-btn"]),
            mk(33, "text", ["text": "Manual"]),
            mk(31, "button", ["popovertarget": "tip"]),
            mk(32, "text", ["text": "Explain"]),
            mk(34, "view", ["id": "bogus-menu", "popover": "bogus"]),
            mk(35, "button", ["popovertarget": "bogus-menu", "popovertargetaction": "hide"], ["press"]),
            mk(36, "text", ["text": "Row"]),
            mk(37, "button", ["id": "bogus-menu-btn", "popovertarget": "bogus-menu"]),
            mk(38, "button", ["id": "panel-to-tip", "popovertarget": "tip", "popovertargetaction": "show"]),
            mk(39, "view", ["id": "child-auto", "popover": "auto"]),
            mk(40, "text", ["text": "Child auto"]),
            mk(41, "view", ["id": "tip-auto", "popover": "auto"]),
            mk(42, "text", ["text": "Tip auto"]),
            mk(43, "view", ["id": "inert-menu", "popover": "auto", "inert": "true"]),
            mk(44, "button", ["popovertarget": "inert-menu", "popovertargetaction": "hide"], ["press"]),
            mk(45, "text", ["text": "Inert"]),
            mk(46, "input", ["id": "panel-field", "value": "hello"]),
            mk(47, "view", ["id": "tip-focus", "popover": "hint"]),
            mk(48, "input", ["id": "tip-field", "value": "search", "autofocus": "true"]),
            mk(49, "view", ["id": "tip-child", "popover": "hint", "accessibilityRole": "tooltip"]),
            mk(50, "text", ["text": "Child tip"]),
            mk(51, "button", ["id": "in-tip-auto"]),
            mk(52, "view", ["id": "in-tip-auto-hint", "popover": "hint"]),
            mk(53, "text", ["text": "Nested hint"]),
            mk(54, "button", ["id": "tip-auto-to-tip", "popovertarget": "tip", "popovertargetaction": "show"]),
            ch(3, [28, 4, 38, 39, 46]), ch(6, [7, 15, 41, 49]), ch(8, [9]), ch(10, [11]), ch(12, [13]),
            ch(17, [18]), ch(16, [17]), ch(19, [20, 21, 22]), ch(25, [26]), ch(31, [32]), ch(24, [25, 31]),
            ch(29, [33, 30]), ch(35, [36]), ch(34, [35]), ch(39, [40]), ch(41, [42, 51, 52, 54]), ch(44, [45]), ch(43, [44]),
            ch(47, [48]), ch(49, [50]), ch(52, [53]),
            ch(1, [2, 5, 14, 23, 27, 37, 3, 6, 8, 10, 12, 16, 19, 24, 29, 34, 43, 47]),
            ["op": "roots", "ids": [1]],
            fr(1, 0, 0, 520, 360), fr(2, 10, 10, 70, 28), fr(5, 90, 10, 70, 28),
            fr(14, 170, 10, 70, 28), fr(23, 250, 10, 70, 28), fr(37, 330, 10, 70, 28), fr(27, 420, 280, 80, 60),
            fr(3, 0, 0, 180, 120), fr(28, 10, 4, 120, 18), fr(4, 10, 24, 120, 24), fr(38, 10, 52, 120, 24),
            fr(46, 10, 80, 140, 24), fr(39, 0, 0, 120, 40), fr(40, 8, 8, 100, 20),
            fr(6, 0, 0, 140, 50), fr(7, 8, 4, 120, 18), fr(15, 8, 24, 80, 20),
            fr(41, 0, 0, 160, 80), fr(42, 8, 4, 100, 18), fr(51, 8, 24, 100, 22), fr(54, 8, 50, 100, 22),
            fr(52, 0, 0, 100, 30), fr(53, 8, 4, 80, 18),
            fr(49, 0, 0, 120, 30), fr(50, 8, 4, 100, 18),
            fr(8, 0, 0, 120, 40), fr(9, 8, 8, 100, 20), fr(10, 0, 0, 140, 60),
            fr(11, 8, 8, 100, 20), fr(12, 0, 0, 120, 40), fr(13, 8, 8, 100, 20),
            fr(16, 0, 0, 120, 40), fr(17, 0, 0, 120, 30), fr(18, 8, 4, 80, 20),
            fr(19, 0, 0, 160, 80), fr(20, 8, 8, 120, 20), fr(21, 8, 32, 60, 24),
            fr(22, 76, 32, 60, 24), fr(24, 0, 0, 120, 40), fr(25, 0, 0, 120, 30),
            fr(26, 8, 4, 80, 20), fr(31, 0, 30, 120, 30), fr(32, 8, 4, 80, 20),
            fr(29, 0, 0, 120, 60), fr(33, 8, 4, 100, 18), fr(30, 8, 24, 100, 30),
            fr(34, 0, 0, 120, 40), fr(35, 0, 0, 120, 30), fr(36, 8, 4, 80, 20),
            fr(43, 0, 0, 120, 40), fr(44, 0, 0, 120, 30), fr(45, 8, 4, 80, 20),
            fr(47, 0, 0, 140, 40), fr(48, 8, 8, 120, 24),
        ], timers: false, motion: false, clock: nil, error: nil))
        return (p, w)
    }

    func click(_ view: NSView, in w: NSWindow, via p: Presenter) {
        let pt = view.convert(NSPoint(x: view.bounds.midX, y: view.bounds.midY), to: nil)
        for type: NSEvent.EventType in [.leftMouseDown, .leftMouseUp] {
            p.menus.pointer(NSEvent.mouseEvent(with: type, location: pt, modifierFlags: [], timestamp: 1,
                                               windowNumber: w.windowNumber, context: nil, eventNumber: 1, clickCount: 1, pressure: 1)!)
        }
    }

    func pressEscape(in w: NSWindow, via p: Presenter) {
        for type: NSEvent.EventType in [.keyDown, .keyUp] {
            _ = p.routeKey(NSEvent.keyEvent(with: type, location: .zero, modifierFlags: [], timestamp: 0,
                                            windowNumber: w.windowNumber, context: nil, characters: "\u{1b}",
                                            charactersIgnoringModifiers: "\u{1b}", isARepeat: false, keyCode: 53)!,
                           focused: true, in: w)
        }
    }

    func flushCommonRunLoop() {
        var ran = false
        RunLoop.main.perform(inModes: [.common]) { ran = true }
        waitFor("the common run-loop turn") { ran }
    }
}
#endif
