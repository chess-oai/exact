#if os(macOS)
import AppKit
import XCTest
import ExactCore
@testable import ExactKit

/// A list row a data update renews for another item (LLP 1078, RenewMac.swift)
/// is a new view to what the Mac kept for the old item, as a destroyed and
/// rebuilt row would be: work queued for the old item does nothing, and the
/// focus is not given back to it.
final class RenewedRowMacTests: XCTestCase {
    private var window: NSWindow!
    private weak var presenter: Presenter?
    override func setUp() { super.setUp(); keyboardNavigation(true) }
    override func tearDown() { presenter?.dialogs.reset(); window?.close(); window = nil }

    /// A pressable row (2) holding a child (9) beside dialog 3, which holds
    /// a field (4) and a button (5) that closes it; a button (6) that
    /// opens the dialog; a box (7) whose context menu is card 8.
    private func fixture() -> Presenter {
        _ = NSApplication.shared
        let p = Presenter()
        presenter = p
        p.dialogs.painted = true
        p.menus.painted = true
        window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 500, height: 400), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = p.viewport
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "view", "handlers": ["press", "pointerdown", "pointerup", "dblclick", "focusout"], "props": ["tabindex": "0"]],
            ["op": "create", "id": 9, "kind": "view", "handlers": ["pointerdown", "pointerup", "focusout"], "props": ["tabindex": "0"]],
            ["op": "create", "id": 3, "kind": "view", "props": ["semanticTag": "dialog", "id": "form"]],
            ["op": "create", "id": 4, "kind": "input", "props": ["value": "draft", "autofocus": "true"]],
            ["op": "create", "id": 5, "kind": "button", "props": ["commandfor": "form", "command": "close"]],
            ["op": "create", "id": 6, "kind": "button", "handlers": ["press"], "props": ["commandfor": "form", "command": "show-modal"]],
            ["op": "create", "id": 7, "kind": "view", "handlers": ["contextmenu"], "props": ["contextPopover": "card"]],
            ["op": "create", "id": 8, "kind": "view", "props": ["popover": "auto", "id": "card"]],
            ["op": "children", "id": 1, "ids": [2, 6, 7, 8, 3]],
            ["op": "children", "id": 2, "ids": [9]],
            ["op": "children", "id": 3, "ids": [4, 5]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 500, "h": 400],
            ["op": "frame", "id": 2, "x": 10, "y": 300, "w": 200, "h": 40],
            ["op": "frame", "id": 9, "x": 10, "y": 5, "w": 60, "h": 30],
            ["op": "frame", "id": 3, "x": 0, "y": 0, "w": 240, "h": 150],
            ["op": "frame", "id": 4, "x": 10, "y": 10, "w": 200, "h": 30],
            ["op": "frame", "id": 5, "x": 10, "y": 80, "w": 80, "h": 30],
            ["op": "frame", "id": 6, "x": 300, "y": 300, "w": 80, "h": 30],
            ["op": "frame", "id": 7, "x": 300, "y": 200, "w": 120, "h": 40],
            ["op": "frame", "id": 8, "x": 260, "y": 20, "w": 200, "h": 100],
        ]))
        return p
    }
    /// A mouse event of `type` at the middle of `view`.
    private func mouse(_ type: NSEvent.EventType, on view: NSView, clicks: Int = 1) throws -> NSEvent {
        let point = view.convert(NSPoint(x: view.bounds.midX, y: view.bounds.midY), to: nil)
        return try XCTUnwrap(NSEvent.mouseEvent(with: type, location: point, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
            windowNumber: window.windowNumber, context: nil, eventNumber: 1, clickCount: clicks, pressure: type == .leftMouseUp ? 0 : 1))
    }
    /// Let every turn queued so far run (the main queue is FIFO).
    private func turn() {
        let turned = expectation(description: "the next turn")
        DispatchQueue.main.async { turned.fulfill() }
        wait(for: [turned], timeout: 5)
    }

    func testAnAssistivePressOfARowRenewedBeforeItRunsPressesNothing() throws {
        let p = fixture(), row = try XCTUnwrap(p.views[2])
        var pressed: [UInt32] = []
        p.onPress = { pressed.append($0) }
        XCTAssertTrue(row.accessibilityPerformPress())
        turn()
        XCTAssertEqual(pressed, [2])
        XCTAssertTrue(row.accessibilityPerformPress())
        p.renew(2)
        turn()
        XCTAssertEqual(pressed, [2], "the new item was not pressed")
    }

    func testADialogClosingGivesNoFocusToARowRenewedWhileItWasOpen() throws {
        let p = fixture(), row = try XCTUnwrap(p.views[2]), dialog = try XCTUnwrap(p.views[3])
        XCTAssertTrue(window.makeFirstResponder(row))
        p.dialogs.show(dialog)
        XCTAssertTrue(p.dialogs.active === dialog)
        XCTAssertFalse(window.firstResponder === row, "the dialog takes the focus")
        p.renew(2)
        p.dialogs.close(dialog)
        XCTAssertNil(p.dialogs.active)
        XCTAssertFalse(window.firstResponder === row, "the focus is not given to the new item")
    }

    /// A `press` that replaces its button's item (the list renews the
    /// button) runs no command for the new item: the dialog stays shut.
    func testAPressThatRenewsItsNodeRunsNoCommandForTheNewItem() throws {
        let p = fixture()
        p.onPress = { [weak p] in if $0 == 6 { p?.renew(6) } }
        p.press(6)
        XCTAssertNil(p.dialogs.active, "the new item asked for no dialog")
        p.onPress = nil
        p.press(6)
        XCTAssertNotNil(p.dialogs.active, "a press that renews nothing opens it")
    }

    /// A `contextmenu` that replaces its node's item opens no menu for the new item.
    func testAContextMenuThatRenewsItsNodeOpensNoMenuForTheNewItem() throws {
        try XCTSkipIf(ExactEnv.agentMode, "the agent presents painted popovers")
        let p = fixture(), source = try XCTUnwrap(p.views[7]), card = try XCTUnwrap(p.views[8])
        defer { p.menus.reset() }
        window.orderFrontRegardless()
        p.onClipboard = { [weak p] id, kind, _ in if id == 7, kind == 10 { p?.renew(7) } }
        source.rightMouseDown(with: try mouse(.rightMouseDown, on: source))
        source.rightMouseUp(with: try mouse(.rightMouseUp, on: source))
        turn()
        XCTAssertFalse(p.menus.isOpen(card), "the new item asked for no menu")
    }

    /// A pointer event a child's handler answers by replacing its row's
    /// item goes no further up to the row, now the new item's: the down,
    /// and in another run the up.
    func testAPointerEventStopsAtARowItsChildRenewed() throws {
        for renewing in [PointerKind.down, .up] {
            let p = fixture(), child = try XCTUnwrap(p.views[9])
            var heard: [String] = []
            p.onPointer = { [weak p] id, phase, _ in
                heard.append("\(id) \(phase)")
                if id == 9, phase == renewing { p?.renew(2) }
            }
            child.mouseDown(with: try mouse(.leftMouseDown, on: child))
            child.mouseUp(with: try mouse(.leftMouseUp, on: child))
            XCTAssertEqual(heard, renewing == .down ? ["9 down", "9 up"] : ["9 down", "2 down", "9 up"])
        }
    }

    /// Focus leaving a row's child for a node outside it: the child's
    /// `focusout` handler replaces the row's item, and the row, now the
    /// new item's, hears no `focusout` of the old item's.
    func testAFocusoutStopsAtARowItsChildRenewed() throws {
        let p = fixture(), child = try XCTUnwrap(p.views[9]), outside = try XCTUnwrap(p.views[6])
        XCTAssertTrue(window.makeFirstResponder(child))
        var heard: [String] = []
        p.onFocusEvent = { [weak p] id, kind, _, _, _ in
            heard.append("\(id) \(kind)")
            if id == 9, kind == "focusout" { p?.renew(2) }
        }
        XCTAssertTrue(window.makeFirstResponder(outside))
        XCTAssertTrue(heard.contains("9 focusout"), "\(heard)")
        XCTAssertFalse(heard.contains("2 focusout"), "\(heard)")
    }

    /// A double click whose press replaces the row's item sends the new item no `dblclick`.
    func testADoubleClickWhosePressRenewsTheRowSendsItNoDblclick() throws {
        let p = fixture(), row = try XCTUnwrap(p.views[2])
        var presses = 0, doubles = 0
        p.onPress = { [weak p] in if $0 == 2 { presses += 1; p?.renew(2) } }
        p.onDblclick = { if $0 == 2 { doubles += 1 } }
        for clicks in [1, 2] {
            row.mouseDown(with: try mouse(.leftMouseDown, on: row, clicks: clicks))
            row.mouseUp(with: try mouse(.leftMouseUp, on: row, clicks: clicks))
        }
        XCTAssertEqual(presses, 2)
        XCTAssertEqual(doubles, 0)
    }
}
#endif
