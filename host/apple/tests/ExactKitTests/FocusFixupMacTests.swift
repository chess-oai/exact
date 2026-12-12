// Where the focus goes when what holds it changes under it, as in Chrome.
#if os(macOS)
import AppKit
import XCTest
@testable import ExactKit

final class FocusFixupMacTests: XCTestCase {
    private var window: NSWindow!
    override func tearDown() { window?.close(); window = nil; KeyboardNavigation.agent = nil }

    /// A page of four stops: a native button, a bare button, a native button
    /// and a field, the middle two in a column.
    private func fixture(navigation: Bool) throws -> Presenter {
        _ = NSApplication.shared
        KeyboardNavigation.agent = navigation
        let p = Presenter()
        var face = ButtonFace(); face.title = "Button"
        p.buttonFace = { _ in face }
        window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 400, height: 300), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.autorecalculatesKeyViewLoop = false
        window.contentView = p.viewport
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 400, "h": 300],
            ["op": "create", "id": 2, "kind": "control", "props": ["type": "button", "id": "first"], "handlers": ["press", "blur"], "style": ["appearance": "auto"]],
            ["op": "frame", "id": 2, "x": 0, "y": 0, "w": 120, "h": 30],
            ["op": "create", "id": 5, "kind": "view", "props": ["id": "column"]],
            ["op": "frame", "id": 5, "x": 0, "y": 40, "w": 400, "h": 100],
            ["op": "create", "id": 3, "kind": "button", "props": ["id": "bare"], "handlers": ["press", "blur"]],
            ["op": "frame", "id": 3, "x": 0, "y": 0, "w": 120, "h": 30],
            ["op": "create", "id": 4, "kind": "control", "props": ["type": "button", "id": "middle"], "handlers": ["press", "blur"], "style": ["appearance": "auto"]],
            ["op": "frame", "id": 4, "x": 0, "y": 50, "w": 120, "h": 30],
            ["op": "create", "id": 6, "kind": "input", "props": ["id": "field", "value": ""]],
            ["op": "frame", "id": 6, "x": 0, "y": 150, "w": 200, "h": 30],
            ["op": "children", "id": 5, "ids": [3, 4]],
            ["op": "children", "id": 1, "ids": [2, 5, 6]], ["op": "roots", "ids": [1]]]))
        p.flushKeyViewLoop()
        return p
    }
    private func tab(_ p: Presenter, back: Bool = false) throws {
        let event = try XCTUnwrap(NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: back ? .shift : [], timestamp: 0,
                                                  windowNumber: window.windowNumber, context: nil, characters: "\t",
                                                  charactersIgnoringModifiers: "\t", isARepeat: false, keyCode: 48))
        if !p.routeKey(event, focused: true, in: window) { window.sendEvent(event) }
    }
    private func focused(_ p: Presenter) -> String? { p.focusedNode?.props["id"] }

    /// A focused control that becomes disabled loses the focus, and its blur
    /// is heard; Tab and Shift-Tab go on from where it stands, with Keyboard
    /// Navigation on (it was a stop) and off (an action had focused it).
    func testAFocusedControlThatBecomesDisabledLosesTheFocusAndTabGoesOnFromIt() throws {
        for navigation in [true, false] {
            for (id, name, back, next) in [(UInt32(4), "middle", false, "field"), (4, "middle", true, "bare"), (3, "bare", false, "middle"),
                                           (2, "first", false, "bare")] {
                let p = try fixture(navigation: navigation)
                var blurs: [UInt32] = []
                p.onBlur = { blurs.append($0) }
                p.focusElement([name])
                XCTAssertEqual(focused(p), name)
                p.apply(wireBatch([["op": "props", "id": id, "set": ["disabled": "true"]]]))
                XCTAssertNil(p.focusedNode, "\(name), navigation \(navigation): a disabled control holds no focus")
                XCTAssertFalse(window.firstResponder === p.keyView(of: try XCTUnwrap(p.views[id])))
                XCTAssertEqual(blurs, [id])
                try tab(p, back: back)
                // With Keyboard Navigation off the buttons are no stops: the field is the next and the only one.
                XCTAssertEqual(focused(p), navigation ? next : "field", "\(name), navigation \(navigation), back \(back)")
                window.close(); window = nil
            }
        }
    }

    /// The place is the disabled control's until the focus goes elsewhere.
    func testTheDisabledControlsPlaceLastsUntilTheFocusMoves() throws {
        let p = try fixture(navigation: true)
        p.focusElement(["middle"])
        p.apply(wireBatch([["op": "props", "id": 4, "set": ["disabled": "true"]]]))
        XCTAssertTrue(p.tabStart === p.controls.controls[4])
        p.focusElement(["first"])
        XCTAssertNil(p.tabStart, "a focus taken since is where Tab goes on from")
    }

    /// `aria-hidden` takes a subtree out of the accessibility tree only: the
    /// button in it keeps the focus and Tab goes on from it. `inert` and a
    /// hidden view still take the focus away.
    func testAriaHiddenAboveTheFocusLeavesItInertAndHiddenDoNot() throws {
        let p = try fixture(navigation: true)
        p.focusElement(["middle"])
        p.apply(wireBatch([["op": "props", "id": 5, "set": ["accessibilityElementsHidden": "true"]]]))
        XCTAssertEqual(focused(p), "middle", "aria-hidden leaves the focus")
        XCTAssertTrue(window.firstResponder === p.controls.controls[4])
        XCTAssertTrue(try XCTUnwrap(p.views[3]).isAccessibilityHidden(), "and still hides the subtree from VoiceOver")
        try tab(p)
        XCTAssertEqual(focused(p), "field")
        p.focusElement(["middle"])
        p.apply(wireBatch([["op": "props", "id": 5, "set": ["inert": "true"]]]))
        XCTAssertNil(p.focusedNode, "inert takes it")
        p.apply(wireBatch([["op": "props", "id": 5, "set": ["inert": "false"]]]))
        p.focusElement(["middle"])
        XCTAssertEqual(focused(p), "middle")
        try XCTUnwrap(p.views[5]).isHidden = true
        p.inputGates.refresh([try XCTUnwrap(p.views[4])])
        XCTAssertNotEqual(focused(p), "middle", "a hidden view takes it")
    }

    /// An `autofocus` node removed and inserted again takes the focus each
    /// time it is inserted. The record that a node was offered goes with it.
    func testAnAutofocusNodeInsertedAgainTakesTheFocusAgain() throws {
        let p = try fixture(navigation: false)
        p.launchAutofocusReleased = true
        for round in 0..<3 {
            let id = UInt32(10 + round)
            p.apply(wireBatch([
                ["op": "create", "id": id, "kind": "button", "props": ["id": "row", "autofocus": "true"], "handlers": ["press"]],
                ["op": "frame", "id": id, "x": 0, "y": 200, "w": 120, "h": 30],
                ["op": "children", "id": 1, "ids": [2, 5, 6, id]]]))
            p.syncAccessibility()
            XCTAssertEqual(p.focusedNode?.id, id, "round \(round): the inserted autofocus node has the focus")
            let row = try XCTUnwrap(p.views[id])
            p.apply(wireBatch([["op": "children", "id": 1, "ids": [2, 5, 6]], ["op": "destroy", "id": id]]))
            XCTAssertFalse(p.autofocusProcessed.contains(ObjectIdentifier(row)), "round \(round): a released node's record goes with it")
            withExtendedLifetime(row) {}
        }
    }

    /// `focusedNode` reads window responders once per attached window (not once per
    /// mounted view), preserving the smallest live session node ID across unordered,
    /// ordered-out, and closed-but-retained windows.
    func testFocusedNodeReadsWindowRespondersAcrossUnorderedOrderedOutAndClosedWindows() throws {
        let p = try fixture(navigation: true)
        let first = try XCTUnwrap(p.views[2]), next = try XCTUnwrap(p.views[3]), other = try XCTUnwrap(p.views[4])

        // Unordered panel (never ordered front): moving a node into it still registers the window.
        let panel = NSWindow(contentRect: window.frame, styleMask: [.titled], backing: .buffered, defer: false)
        panel.isReleasedWhenClosed = false
        defer { panel.close() }
        panel.contentView?.addSubview(other)
        XCTAssertTrue(window.makeFirstResponder(p.keyView(of: first)))
        XCTAssertTrue(panel.makeFirstResponder(p.keyView(of: other)))
        XCTAssertTrue(p.focusedNode === first, "smallest live node ID wins across windows")

        // Ordered-out and closed-but-retained windows still report their live first responder.
        window.orderOut(nil)
        XCTAssertTrue(p.focusedNode === first)
        XCTAssertTrue(window.makeFirstResponder(p.keyView(of: next)))
        XCTAssertTrue(p.focusedNode === next)
        p.apply(wireBatch([["op": "destroy", "id": 3]]))
        XCTAssertTrue(p.focusedNode === other, "destroying lower-ID focus falls through to unordered panel")

        panel.close()
        XCTAssertTrue(p.focusedNode === other, "closed-but-retained window keeps its live responder")
        XCTAssertTrue(panel.makeFirstResponder(nil))
        XCTAssertNil(p.focusedNode)

        // Responder walk runs once per window, not once per mounted view.
        final class Responder: NSView {
            var walks = 0
            override var acceptsFirstResponder: Bool { true }
            override var superview: NSView? { walks += 1; return super.superview }
        }
        let responder = Responder(frame: .zero)
        window.contentView?.addSubview(responder)
        XCTAssertTrue(window.makeFirstResponder(responder))
        responder.walks = 0
        XCTAssertNil(p.focusedNode)
        XCTAssertEqual(responder.walks, 1, "one walk from the window's responder")
    }
    /// A blur no focus follows owes its `focusout` until the main queue's next turn. A key or a
    /// press AppKit dispatches first, from its queue, now hears it after that `focusout`, which
    /// follows the `blur` (UI Events §3.3.2), and it comes once. Each event here is dispatched in
    /// the turn of the blur, as a queued one is. The focus moved from one field straight to
    /// another still pairs them: one `focusout`, naming the field the focus went to. One a
    /// `focusout` handler's own blur owes goes before the key too.
    func testAnOwedFocusoutGoesBeforeTheNextKeyOrPress() throws {
        _ = NSApplication.shared
        clicksArriveAsInTheKeyWindow()
        let session = ExactApp.shared.makeSession(label: "owed-focusout")
        defer { session.destroy() }
        let p = session.presenter
        window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 300, height: 200), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = ExactView(session: session)
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "handlers": ["key", "focusout", "pointerdown"]],
            ["op": "create", "id": 2, "kind": "input", "props": ["id": "a", "value": ""], "handlers": ["blur"]],
            ["op": "create", "id": 3, "kind": "input", "props": ["id": "b", "value": ""]],
            ["op": "children", "id": 1, "ids": [2, 3]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 300, "h": 200],
            ["op": "frame", "id": 2, "x": 10, "y": 10, "w": 200, "h": 30],
            ["op": "frame", "id": 3, "x": 10, "y": 50, "w": 200, "h": 30]]))
        window.makeKeyAndOrderFront(nil)
        var heard: [String] = []
        p.onFocusEvent = { _, kind, target, related, _ in if kind == "focusout" { heard.append("focusout \(target)>\(related ?? "-")") } }
        p.onBlur = { heard.append("blur \($0)") }
        p.onKey = { _, press in heard.append("key \(press.chord)") }
        p.onPointer = { _, kind, _ in if kind == .down { heard.append("pointerdown") } }
        func focusA() throws {
            XCTAssertTrue(window.makeFirstResponder(try XCTUnwrap(p.views[2]?.field)))
            waitForMainQueue()
            heard = []
        }
        let key = try XCTUnwrap(NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0, windowNumber: window.windowNumber,
                                                 context: nil, characters: "b", charactersIgnoringModifiers: "b", isARepeat: false, keyCode: 11))
        try focusA()
        window.makeFirstResponder(nil)
        NSApp.sendEvent(key)
        XCTAssertEqual(heard, ["blur 2", "focusout a>-", "key b"])
        waitForMainQueue()
        XCTAssertEqual(heard, ["blur 2", "focusout a>-", "key b"], "the focusout came once")

        // The page's ground, below both fields.
        try focusA()
        window.makeFirstResponder(nil)
        for type in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
            NSApp.sendEvent(try XCTUnwrap(NSEvent.mouseEvent(with: type, location: NSPoint(x: 250, y: 20), modifierFlags: [], timestamp: 0,
                                                             windowNumber: window.windowNumber, context: nil, eventNumber: 1, clickCount: 1, pressure: 1)))
        }
        XCTAssertEqual(heard, ["blur 2", "focusout a>-", "pointerdown"])

        try focusA()
        XCTAssertTrue(window.makeFirstResponder(try XCTUnwrap(p.views[3]?.field)))
        NSApp.sendEvent(key)
        waitForMainQueue()
        XCTAssertEqual(heard, ["blur 2", "focusout a>b", "key b"])

        // A `focusout` handler that focuses the other field and blurs it owes that field's `focusout`
        // in turn, and it too goes before the key.
        try focusA()
        p.onFocusEvent = { [unowned window] _, kind, target, related, _ in
            guard kind == "focusout" else { return }
            heard.append("focusout \(target)>\(related ?? "-")")
            if target == "a", let b = p.views[3]?.field { window?.makeFirstResponder(b); window?.makeFirstResponder(nil) }
        }
        window.makeFirstResponder(nil)
        NSApp.sendEvent(key)
        XCTAssertEqual(heard, ["blur 2", "focusout a>-", "focusout b>-", "key b"])
    }

    /// The same owed `focusout` goes first before a pinch (in the pinch's own turn), before
    /// a key another session's monitor routes to that session's page (two sessions side by side,
    /// the second first in the window so it has the page's keys; each order of their monitors),
    /// and before the release of the driver's key, whose down's handler blurred the field.
    func testAnOwedFocusoutGoesBeforeAPinchAnotherSessionsKeyAndTheDriversRelease() throws {
        _ = NSApplication.shared
        window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 600, height: 200), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        let content = NSView(frame: NSRect(x: 0, y: 0, width: 600, height: 200))
        window.contentView = content
        var heard: [String] = []
        func page(_ label: String, at x: CGFloat) -> (ExactSession, ExactView) {
            let session = ExactApp.shared.makeSession(label: label)
            let view = ExactView(session: session)
            view.frame = NSRect(x: x, y: 0, width: 300, height: 200)
            let p = session.presenter
            p.apply(wireBatch([
                ["op": "create", "id": 1, "kind": "view", "handlers": ["key", "keyup", "focusout"]],
                ["op": "create", "id": 2, "kind": "input", "props": ["id": label, "value": ""]],
                ["op": "children", "id": 1, "ids": [2]], ["op": "roots", "ids": [1]],
                ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 300, "h": 200],
                ["op": "frame", "id": 2, "x": 10, "y": 10, "w": 200, "h": 30]]))
            p.onFocusEvent = { _, kind, target, _, _ in if kind == "focusout" { heard.append("focusout \(target)") } }
            p.onKey = { _, press in heard.append("\(label) key\(press.up ? "up" : "") \(press.chord)") }
            return (session, view)
        }
        let key = try XCTUnwrap(NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0, windowNumber: window.windowNumber,
                                                 context: nil, characters: "b", charactersIgnoringModifiers: "b", isARepeat: false, keyCode: 11))
        func focus(_ session: ExactSession) throws {
            XCTAssertTrue(window.makeFirstResponder(try XCTUnwrap(session.presenter.views[2]?.field)))
            waitForMainQueue()
            heard = []
        }
        for firstMonitor in ["b", "a"] {
            let (a, viewA) = page("a", at: 300), (b, viewB) = page("b", at: 0)
            defer { a.destroy(); b.destroy(); viewA.removeFromSuperview(); viewB.removeFromSuperview() }
            // Each view installs its monitor as it comes into the window; `b` stays the first subview.
            if firstMonitor == "b" { content.addSubview(viewB); content.addSubview(viewA) }
            else { content.addSubview(viewA); content.addSubview(viewB, positioned: .below, relativeTo: viewA) }
            window.makeKeyAndOrderFront(nil)

            try focus(a)
            window.makeFirstResponder(nil)
            // AppKit routes a pinch the test makes to no view (the driver calls `magnify(with:)` itself),
            // so the check is the monitor's: the `focusout` comes in the pinch's own turn.
            NSApp.sendEvent(try XCTUnwrap(Agent.magnifyEvent(at: NSPoint(x: 550, y: 20), in: window, delta: 0.1, phase: 1)))
            XCTAssertEqual(heard, ["focusout a"], "a pinch, monitor \(firstMonitor) first")

            try focus(a)
            window.makeFirstResponder(nil)
            NSApp.sendEvent(key)
            XCTAssertEqual(heard, ["focusout a", "b key b"], "another session's key, monitor \(firstMonitor) first")

            try focus(a)
            a.presenter.onKey = { [unowned window] _, press in
                heard.append("a key\(press.up ? "up" : "") \(press.chord)")
                if !press.up { window?.makeFirstResponder(nil) }
            }
            _ = a.agentInstance.type(["id": 2, "key": "b"])
            XCTAssertEqual(heard, ["a key b", "focusout a", "a keyup b"], "the driver's key, monitor \(firstMonitor) first")
        }
    }
}
#endif
