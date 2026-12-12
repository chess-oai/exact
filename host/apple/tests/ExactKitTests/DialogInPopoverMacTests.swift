#if os(macOS)
import AppKit
import XCTest
@testable import ExactKit

class DialogInPopoverMacTests: XCTestCase {
    private var window: NSWindow!
    private var presenter: Presenter?
    var painted: Bool { true }
    /// A button takes the focus where Keyboard Navigation is on (LLP 1115.000 D7.2).
    override func setUp() { super.setUp(); keyboardNavigation(true) }
    override func tearDown() {
        presenter?.reset()
        presenter = nil
        window?.close()
        window = nil
        super.tearDown()
    }

    private func fixture() -> Presenter {
        _ = NSApplication.shared
        let p = Presenter()
        presenter = p
        p.dialogs.painted = painted
        p.menus.painted = true
        window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 500, height: 400),
                          styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = p.viewport
        func create(_ id: Int, _ kind: String = "view", _ props: [String: String] = [:]) -> [String: Any] {
            ["op": "create", "id": id, "kind": kind, "props": props]
        }
        func frame(_ id: Int, _ x: Int, _ y: Int, _ w: Int, _ h: Int) -> [String: Any] {
            ["op": "frame", "id": id, "x": x, "y": y, "w": w, "h": h]
        }
        p.apply(wireBatch([
            create(1),
            create(2, "button", ["popovertarget": "pop"]),
            create(3, "view", ["popover": "auto", "id": "pop"]),
            create(4, "button", ["commandfor": "form", "command": "show-modal"]),
            create(5, "view", ["semanticTag": "dialog", "id": "form", "closedby": "any"]),
            create(6, "input", ["value": "draft", "autofocus": "true"]),
            create(7, "button", ["commandfor": "form", "command": "close"]),
            create(8, "input", ["value": "previous"]),
            create(9, "view", ["popover": "auto", "id": "other"]),
            create(10, "button", ["popovertarget": "other"]),
            create(11, "view", ["semanticTag": "dialog", "id": "inner"]),
            create(12, "input", ["value": "inner draft"]),
            ["op": "children", "id": 1, "ids": [2, 3]],
            ["op": "children", "id": 3, "ids": [4, 5, 8]],
            ["op": "children", "id": 5, "ids": [6, 7, 9, 10]],
            ["op": "children", "id": 9, "ids": [11]],
            ["op": "children", "id": 11, "ids": [12]],
            ["op": "roots", "ids": [1]],
            frame(1, 0, 0, 500, 400), frame(2, 10, 10, 80, 30), frame(3, 0, 0, 240, 150),
            frame(4, 10, 10, 120, 30), frame(5, 0, 0, 220, 120), frame(6, 10, 10, 200, 30),
            frame(7, 10, 80, 80, 30), frame(8, 10, 50, 200, 30), frame(9, 0, 0, 100, 60),
            frame(10, 145, 80, 60, 30), frame(11, 0, 0, 200, 120), frame(12, 10, 10, 180, 30),
        ]))
        return p
    }

    func testButtonOpensItsDialogAndClosingGivesFocusBackToThePopover() throws {
        let p = fixture(), pop = p.views[3]!, dialog = p.views[5]!
        p.press(2)
        let previous = try XCTUnwrap(p.views[8]?.field)
        XCTAssertTrue(window.makeFirstResponder(previous))
        let range = NSRange(location: 1, length: 3)
        try XCTUnwrap(previous.currentEditor() as? NSTextView).setSelectedRange(range)
        p.press(4)
        XCTAssertTrue(p.dialogs.active === dialog)
        XCTAssertTrue(p.menus.isOpen(pop))
        XCTAssertTrue(p.views[4]!.inert)
        XCTAssertFalse(p.views[6]!.inert)
        let front = try XCTUnwrap(dialog.window)
        if painted { XCTAssertTrue(front === window); XCTAssertTrue(dialog.superview is DialogBackdrop) }
        else { XCTAssertTrue(front === window.attachedSheet) }
        XCTAssertTrue(p.dialogs.focusOwner(front) === p.views[6]?.field)

        // A batch runs both hosts' sync and reorders the painted layers.
        p.apply(wireBatch([["op": "frame", "id": 8, "x": 20, "y": 50, "w": 200, "h": 30]]))
        XCTAssertEqual(p.openTopLayer.frames.map { $0.0 }, [3, 5])
        XCTAssertEqual(p.openTopLayer.modal, 1)
        if painted {
            let backdrop = try XCTUnwrap(dialog.superview)
            XCTAssertTrue(p.viewport.subviews.last === backdrop)
            XCTAssertGreaterThanOrEqual(backdrop.layer!.zPosition, pop.superview!.layer!.zPosition)
        }

        p.press(7)
        XCTAssertNil(p.dialogs.active)
        XCTAssertTrue(p.menus.isOpen(pop) && !p.views[4]!.inert)
        XCTAssertTrue(p.dialogs.focusOwner(window) === previous)
        XCTAssertEqual((previous.currentEditor() as? NSTextView)?.selectedRange(), range)
        XCTAssertTrue(dialog.isHidden && dialog.superview === pop.container)
    }

    func testPointerAndEscapeLeaveTheHoldingPopoverOpen() throws {
        let p = fixture(), pop = p.views[3]!, dialog = p.views[5]!
        p.press(2)
        p.dialogCommand("showModal", "form")
        let front = try XCTUnwrap(p.dialogs.active?.window)
        click(center(of: p.views[6]!), in: front, presenter: p)
        XCTAssertTrue(p.dialogs.active === dialog && p.menus.isOpen(pop))
        escape(in: front, presenter: p)
        XCTAssertNil(p.dialogs.active)
        XCTAssertTrue(p.menus.isOpen(pop), "Escape closes the dialog only")

        p.dialogCommand("showModal", "form")
        click(center(of: p.views[2]!), in: window, presenter: p)
        XCTAssertNil(p.dialogs.active, "closedby=any dismisses the dialog on its backdrop or behind its sheet")
        XCTAssertTrue(p.menus.isOpen(pop))
        click(NSPoint(x: 450, y: 40), in: window, presenter: p)
        XCTAssertFalse(p.menus.isOpen(pop), "outside clicks light-dismiss again")
    }

    func testNestedPresentationsKeepOpeningOrderAndDismissInTwoPointerSteps() throws {
        let p = fixture(), outer = p.views[3]!, inner = p.views[9]!
        p.press(2)
        p.press(4)
        p.press(10)
        p.dialogCommand("showModal", "inner")
        XCTAssertEqual(p.openTopLayer.frames.map { $0.0 }, [3, 5, 9, 11])
        XCTAssertEqual(p.openTopLayer.modal, 3)
        XCTAssertTrue(outer.inert && inner.inert)

        escape(in: try XCTUnwrap(p.dialogs.active?.window), presenter: p)
        XCTAssertEqual(p.openTopLayer.frames.map { $0.0 }, [3, 5, 9])
        XCTAssertFalse(inner.inert)
        let firstDialogWindow = try XCTUnwrap(p.dialogs.active?.window)
        escape(in: firstDialogWindow, presenter: p)
        XCTAssertEqual(p.openTopLayer.frames.map { $0.0 }, [3, 5])

        let outside = NSPoint(x: 450, y: 40)
        p.press(10)
        click(outside, in: window, presenter: p)
        XCTAssertEqual(p.openTopLayer.frames.map { $0.0 }, [3], "one click dismisses the upper auto popover and the light-dismiss dialog")
        click(outside, in: window, presenter: p)
        XCTAssertTrue(p.openTopLayer.frames.isEmpty)

        p.apply(wireBatch([["op": "props", "id": 5, "set": ["closedby": "closerequest"]]]))
        p.press(2)
        p.press(4)
        p.press(10)
        click(outside, in: window, presenter: p)
        XCTAssertEqual(p.openTopLayer.frames.map { $0.0 }, [3, 5], "only the upper auto popover light-dismisses")
    }

    func testAnInvokerInAnotherPopoverKeepsBothBelowTheDialog() {
        let p = fixture()
        p.apply(wireBatch([
            ["op": "children", "id": 5, "ids": [6, 7]],
            ["op": "children", "id": 3, "ids": [4, 5, 8, 10]],
            ["op": "children", "id": 1, "ids": [2, 3, 9]],
        ]))
        p.press(2)
        p.press(10)
        XCTAssertEqual(p.openTopLayer.frames.map { $0.0 }, [3, 9])
        p.dialogCommand("showModal", "inner")
        p.apply(wireBatch([]))
        XCTAssertEqual(p.openTopLayer.frames.map { $0.0 }, [3, 9, 11])
        XCTAssertEqual(p.openTopLayer.modal, 2)
        XCTAssertTrue(p.views[3]!.inert && p.views[9]!.inert)
        XCTAssertFalse(p.views[12]!.inert)
        p.dialogCommand("close", "inner")
        XCTAssertEqual(p.openTopLayer.frames.map { $0.0 }, [3, 9])
        XCTAssertFalse(p.views[3]!.inert || p.views[9]!.inert)
    }

    func testASiblingDialogClosesTheOpenPopover() {
        let p = fixture()
        p.apply(wireBatch([
            ["op": "create", "id": 13, "kind": "view", "props": ["semanticTag": "dialog", "id": "sibling"]],
            ["op": "children", "id": 1, "ids": [2, 3, 13]],
            ["op": "frame", "id": 13, "x": 0, "y": 0, "w": 240, "h": 100],
        ]))
        p.press(2)
        p.dialogCommand("showModal", "sibling")
        XCTAssertEqual(p.openTopLayer.frames.map { $0.0 }, [13])

        p.dialogCommand("close", "sibling")
        p.press(2)
        p.press(4)
        p.dialogCommand("showModal", "sibling")
        XCTAssertEqual(p.openTopLayer.frames.map { $0.0 }, [3, 5, 13])
        p.dialogCommand("close", "sibling")
        XCTAssertTrue(p.dialogs.active === p.views[5])
    }

    func testContextPopoverKeepsTheAutoPopoverBelowTheDialog() throws {
        let p = fixture()
        p.apply(wireBatch([
            ["op": "props", "id": 9, "set": ["popover": "manual"]],
            ["op": "props", "id": 12, "set": ["contextPopover": "context"]],
            ["op": "create", "id": 13, "kind": "view", "props": ["id": "context", "popover": "auto"]],
            ["op": "children", "id": 5, "ids": [6, 7]],
            ["op": "children", "id": 3, "ids": [4, 5, 8, 10]],
            ["op": "children", "id": 11, "ids": [12, 13]],
            ["op": "children", "id": 1, "ids": [2, 3, 9]],
            ["op": "frame", "id": 13, "x": 0, "y": 0, "w": 80, "h": 40],
        ]))
        p.press(2)
        p.press(10)
        p.dialogCommand("showModal", "inner")
        let target = try XCTUnwrap(p.views[12]), context = try XCTUnwrap(p.views[13])
        p.menus.context(target, at: center(of: target))
        waitFor("the context popover opens") { p.menus.isOpen(context) }
        XCTAssertEqual(p.openTopLayer.frames.map { $0.0 }, [3, 9, 11, 13])
    }

    func testClosingTheLowerPaintedDialogLeavesTheUpperDialogsPopoverOpen() throws {
        try XCTSkipUnless(painted, "closing a parent sheet also closes its child sheet")
        let p = fixture()
        p.apply(wireBatch([
            ["op": "children", "id": 5, "ids": [6, 7, 11]],
            ["op": "children", "id": 11, "ids": [12, 9, 10]],
            ["op": "children", "id": 9, "ids": []],
        ]))
        p.press(2)
        p.press(4)
        p.dialogCommand("showModal", "inner")
        p.press(10)
        XCTAssertEqual(p.openTopLayer.frames.map { $0.0 }, [3, 5, 11, 9])
        p.dialogCommand("close", "form")
        XCTAssertEqual(p.openTopLayer.frames.map { $0.0 }, [3, 11, 9])
        XCTAssertFalse(p.views[9]!.inert)
    }

    private func makeAlert(in p: Presenter) throws -> NodeView {
        let dialog = try XCTUnwrap(p.views[5])
        dialog.props["accessibilityRole"] = "alertdialog"
        dialog.props["closedby"] = "closerequest"
        p.apply(wireBatch([
            ["op": "create", "id": 13, "kind": "text", "props": ["text": "Continue editing?"]],
            ["op": "create", "id": 14, "kind": "text", "props": ["text": "Continue"]],
            ["op": "create", "id": 15, "kind": "button", "props": ["commandfor": "form", "command": "close"], "handlers": ["press"]],
            ["op": "children", "id": 15, "ids": [14]],
            ["op": "children", "id": 5, "ids": [13, 15, 7]],
        ]))
        return dialog
    }

    func testAConfirmationUsesNSAlertAndKeepsItsHoldingPopover() throws {
        let p = fixture(), dialog = try makeAlert(in: p), pop = try XCTUnwrap(p.views[3])
        p.apply(wireBatch([
            ["op": "create", "id": 16, "kind": "view", "props": ["id": "unrelated", "popover": "manual"]],
            ["op": "children", "id": 1, "ids": [2, 3, 11, 16]],
        ]))
        var pressed: [UInt32] = []
        p.onPress = { pressed.append($0) }
        p.press(2)
        p.menus.action("showPopover", ["unrelated"])
        XCTAssertEqual(p.openTopLayer.frames.map { $0.0 }, [3, 16])
        let previous = try XCTUnwrap(p.views[8]?.field)
        XCTAssertTrue(window.makeFirstResponder(previous))
        p.press(4)
        XCTAssertTrue(p.alerts.isOpen(dialog))
        let alert = try XCTUnwrap(p.alerts.presented?.alert)
        XCTAssertTrue(window.attachedSheet === alert.window)
        XCTAssertTrue(p.menus.isOpen(pop))
        XCTAssertTrue(p.dialogs.focusOwner(window) === previous)
        // The `manual` popover stays open beneath the modal, as HTML's `showModal` leaves it.
        XCTAssertEqual(p.openTopLayer.frames.map { $0.0 }, [3, 16, 5])
        XCTAssertEqual(p.openTopLayer.modal, 2)
        p.apply(wireBatch([]))
        click(NSPoint(x: 450, y: 40), in: window, presenter: p)
        escape(in: window, presenter: p)
        XCTAssertTrue(p.alerts.isOpen(dialog) && p.menus.isOpen(pop), "neither a click nor Escape in the page's window is the popover's")
        if !painted {
            p.dialogCommand("showModal", "inner")
            let front = try XCTUnwrap(alert.window.attachedSheet)
            XCTAssertEqual(p.openTopLayer.frames.map { $0.0 }, [3, 16, 5, 11])
            XCTAssertEqual(p.openTopLayer.modal, 3)
            XCTAssertFalse(p.views[12]!.inert)
            XCTAssertTrue(p.dialogs.focusOwner(front) === p.views[12]?.field)
            escape(in: front, presenter: p)
            XCTAssertNil(alert.window.attachedSheet)
            XCTAssertTrue(p.alerts.isOpen(dialog))
        }
        let focusBeforeClosing = p.dialogs.focusOwner(window)
        alert.buttons[0].performClick(nil)
        waitForMainQueue()
        XCTAssertEqual(pressed, [15])
        XCTAssertFalse(p.alerts.isOpen(dialog))
        XCTAssertTrue(p.menus.isOpen(pop) && !pop.inert)
        XCTAssertTrue(p.dialogs.focusOwner(window) === focusBeforeClosing)
        XCTAssertEqual(p.openTopLayer.frames.map { $0.0 }, [3, 16])
        click(NSPoint(x: 450, y: 40), in: window, presenter: p)
        XCTAssertFalse(p.menus.isOpen(pop))
    }

    func testHidingTheAlertsHoldingPopoverClosesItOnceAndResetIsSilent() throws {
        let p = fixture(), dialog = try makeAlert(in: p)
        dialog.handlers.insert("close")
        var closed: [UInt32] = []
        p.onClose = { closed.append($0) }
        p.press(2)
        p.press(4)
        XCTAssertTrue(p.alerts.isOpen(dialog))
        p.menus.action("hidePopover", ["pop"])
        waitForMainQueue()
        XCTAssertFalse(p.alerts.isOpen(dialog))
        XCTAssertNil(window.attachedSheet)
        XCTAssertEqual(closed, [5])

        p.press(2)
        p.press(4)
        XCTAssertTrue(p.alerts.isOpen(dialog))
        p.apply(wireBatch([["op": "props", "id": 3, "set": ["popover": "manual"]]]))
        waitForMainQueue()
        XCTAssertFalse(p.alerts.isOpen(dialog))
        XCTAssertEqual(closed, [5, 5])

        p.press(2)
        p.press(4)
        XCTAssertTrue(p.alerts.isOpen(dialog))
        p.menus.reset()
        waitForMainQueue()
        XCTAssertFalse(p.alerts.isOpen(dialog))
        XCTAssertEqual(closed, [5, 5])
    }

    func testShowModalLeavesADialogThatIsAlreadyOpenAsAPopover() {
        let p = fixture()
        p.apply(wireBatch([["op": "props", "id": 5, "set": ["popover": "manual"]]]))
        p.press(2)
        p.menus.action("showPopover", ["form"])
        XCTAssertEqual(p.openTopLayer.frames.map { $0.0 }, [3, 5])
        p.dialogCommand("showModal", "form")
        XCTAssertNil(p.openTopLayer.modal)
        XCTAssertEqual(p.openTopLayer.frames.map { $0.0 }, [3, 5])
    }

    func testHidingOrRemovingTheInvokerClosesTheHeldDialogOnce() {
        let p = fixture()
        p.views[5]?.handlers.insert("close")
        var closed: [UInt32] = []
        p.onClose = { closed.append($0) }

        let opener = p.views[2]!
        XCTAssertTrue(window.makeFirstResponder(opener))
        p.press(2)
        XCTAssertTrue(window.makeFirstResponder(p.views[8]?.field))
        p.press(4)
        p.menus.action("hidePopover", ["pop"])
        XCTAssertTrue(p.openTopLayer.frames.isEmpty)
        XCTAssertNil(window.attachedSheet)
        XCTAssertTrue(p.dialogs.focusOwner(window) === opener, "the focus goes back through the popover to what held it before")
        waitForMainQueue()
        XCTAssertEqual(closed, [5])

        p.press(2)
        p.press(4)
        p.apply(wireBatch([["op": "children", "id": 1, "ids": [3]], ["op": "destroy", "id": 2]]))
        XCTAssertTrue(p.openTopLayer.frames.isEmpty)
        XCTAssertNil(window.attachedSheet)
        waitForMainQueue()
        XCTAssertEqual(closed, [5, 5])
    }

    func testRemovingTheDialogRetiresItSilently() {
        let p = fixture()
        p.views[5]?.handlers.insert("close")
        p.onClose = { _ in XCTFail("a removed dialog reports no close") }

        p.press(2)
        p.press(4)
        p.apply(wireBatch([["op": "children", "id": 3, "ids": [4, 8]], ["op": "destroy", "id": 5]]))
        waitForMainQueue()
        XCTAssertEqual(p.openTopLayer.frames.map { $0.0 }, [3])
    }

    func testRemovingThePopoverAndItsDialogRetiresBothSilently() {
        let p = fixture()
        p.views[5]?.handlers.insert("close")
        p.onClose = { _ in XCTFail("a removed dialog reports no close") }
        p.press(2)
        p.press(4)
        p.apply(wireBatch([
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "destroy", "id": 5],
            ["op": "destroy", "id": 3],
        ]))
        waitForMainQueue()
        XCTAssertTrue(p.openTopLayer.frames.isEmpty)
        XCTAssertNil(window.attachedSheet)
    }

    func testResetRetiresThePopoverAndItsDialogSilently() {
        let p = fixture()
        p.views[5]?.handlers.insert("close")
        p.onClose = { _ in XCTFail("a reset reports no close") }
        p.press(2)
        p.press(4)
        XCTAssertNotNil(p.dialogs.active)
        p.reset()
        waitForMainQueue()
        XCTAssertTrue(p.openTopLayer.frames.isEmpty)
        XCTAssertNil(window.attachedSheet)
    }

    func testAViewLeavingItsWindowRetiresADialogOverTheHeldOneSilently() {
        let p = fixture()
        p.apply(wireBatch([
            ["op": "create", "id": 13, "kind": "view", "props": ["semanticTag": "dialog", "id": "sibling"], "handlers": ["close"]],
            ["op": "children", "id": 1, "ids": [2, 3, 13]],
            ["op": "frame", "id": 13, "x": 0, "y": 0, "w": 240, "h": 100],
        ]))
        p.views[5]?.handlers.insert("close")
        p.onClose = { _ in XCTFail("a reset reports no close") }
        p.press(2)
        p.press(4)
        p.dialogCommand("showModal", "sibling")
        XCTAssertEqual(p.openTopLayer.frames.map { $0.0 }, [3, 5, 13], "a modal over the held dialog closes nothing beneath it")
        // What `ExactView` does as it leaves its window.
        p.menus.reset()
        p.dialogs.reset()
        waitForMainQueue()
        XCTAssertTrue(p.openTopLayer.frames.isEmpty)
        XCTAssertNil(window.attachedSheet)
    }
}

private func center(of view: NSView) -> NSPoint {
    view.convert(NSPoint(x: view.bounds.midX, y: view.bounds.midY), to: nil)
}

private func escape(in window: NSWindow, presenter: Presenter) {
    for type in [NSEvent.EventType.keyDown, .keyUp] {
        let event = NSEvent.keyEvent(with: type, location: .zero, modifierFlags: [], timestamp: 0,
            windowNumber: window.windowNumber, context: nil, characters: "\u{1b}", charactersIgnoringModifiers: "\u{1b}", isARepeat: false, keyCode: 53)!
        _ = presenter.routeKey(event, focused: true)
    }
}

private func click(_ point: NSPoint, in window: NSWindow, presenter: Presenter) {
    let content = window.contentView!
    let hit = content.hitTest(content.superview?.convert(point, from: nil) ?? point)
    for event in mouseClick(point, in: window) {
        presenter.menus.pointer(event)
        if !presenter.dialogs.pointer(event), let backdrop = hit as? DialogBackdrop {
            if event.type == .leftMouseDown { backdrop.mouseDown(with: event) } else { backdrop.mouseUp(with: event) }
        }
    }
}

private func mouseClick(_ point: NSPoint, in window: NSWindow) -> [NSEvent] {
    [NSEvent.EventType.leftMouseDown, .leftMouseUp].map { type in
        NSEvent.mouseEvent(with: type, location: point, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
            windowNumber: window.windowNumber, context: nil, eventNumber: 1, clickCount: 1, pressure: type == .leftMouseDown ? 1 : 0)!
    }
}

final class DialogSheetInPopoverMacTests: DialogInPopoverMacTests {
    override var painted: Bool { false }
}

// Run the key-window case with the other tests that activate this process.
extension SheetHostMacTests {
    private static let popoverDialogPage = """
    component Probe
      state hit = "unread"
      action read(e: PointerEvent)
        hit = elementsFromPoint(e.clientX, e.clientY).join(",")
      view
        column id="page" width="100%" height="100%" padding=20 gap=12
          button testId="open" popovertarget="pop"
            text "Open"
          text hit testId="status"
          box id="painted" testId="painted" popover="manual" width=60 height=40
          column id="pop" testId="pop" popover="auto" padding=16 gap=8 width=220
            input id="pop-field" testId="pop-field" value="previous" width=180
            button testId="show" command="show-modal" commandfor="form"
              text "Edit"
            dialog id="form" testId="form" width=360 padding=20 pointermove=read
              input testId="edit" width=300 autofocus=true
              button testId="ok" command="close" commandfor="form"
                text "OK"

    """

    func testTheRunnerReadsAPaintedPopoverBelowTheSheetAsInert() throws {
        let f = try SheetFixture(page: Self.popoverDialogPage)
        defer { f.close() }
        let p = f.presenter
        p.menus.painted = true
        p.dialogs.painted = false
        try f.press("open")
        let pop = try f.node("pop"), dialog = try f.node("form")
        let clip = p.viewport.contentView
        let local = clip.convert(NSPoint(x: 6, y: 6), from: pop)
        let point = NSPoint(x: local.x - clip.bounds.minX, y: local.y - clip.bounds.minY)
        XCTAssertEqual(p.openTopLayer.frames.map { $0.0 }, [pop.id])
        let sample = PointerSample(x: 0, y: 0, buttons: 0, pressure: 0, type: "mouse", id: 1, clientX: point.x, clientY: point.y)
        f.session.apply(f.session.runtime.pointer(dialog.id, .move, sample, now: f.session.now()))
        XCTAssertTrue(f.status.split(separator: ",").contains("pop"), "the point is on the popover: \(f.status)")
        try f.press("show")
        XCTAssertEqual(p.openTopLayer.frames.map { $0.0 }, [pop.id, dialog.id])
        XCTAssertEqual(p.openTopLayer.modal, 1)
        XCTAssertTrue(pop.inert)
        f.session.apply(f.session.runtime.pointer(dialog.id, .move, sample, now: f.session.now()))
        XCTAssertEqual(f.status, "", "nothing beneath the modal answers a point read")
        try f.press("ok")
        XCTAssertFalse(pop.inert)
        XCTAssertEqual(p.openTopLayer.frames.map { $0.0 }, [pop.id])
    }

    func testANativePopoverStaysOpenAndInertUnderItsSheet() throws {
        let f = try SheetFixture(page: Self.popoverDialogPage)
        defer { f.close() }
        let p = f.presenter
        p.menus.painted = false
        p.dialogs.painted = false
        f.window.setFrameOrigin(NSPoint(x: 120, y: 100))
        f.window.orderFrontRegardless()
        try f.press("open")

        let pop = try f.node("pop"), native = try XCTUnwrap(p.menus.windowed.first)
        let popup = try XCTUnwrap(native.window), previous = try XCTUnwrap(try f.node("pop-field").field)
        XCTAssertTrue(native.popover.isShown)
        XCTAssertEqual(native.popover.behavior, .transient)
        XCTAssertTrue(popup.makeFirstResponder(previous))
        let range = NSRange(location: 2, length: 3)
        try XCTUnwrap(previous.currentEditor() as? NSTextView).setSelectedRange(range)

        p.menus.action("showPopover", ["painted"])
        let painted = try f.node("painted")
        XCTAssertTrue(painted.window === f.window)
        XCTAssertEqual(p.openTopLayer.frames.map { $0.0 }, [painted.id, pop.id])
        try f.press("show")
        let sheet = try XCTUnwrap(f.window.attachedSheet), dialog = try f.node("form")
        XCTAssertTrue(native.popover.isShown && p.menus.isOpen(pop))
        let windows = NSWindow.windowNumbers(options: [])?.map(\.intValue) ?? []
        let sheetDepth = try XCTUnwrap(windows.firstIndex(of: sheet.windowNumber), "\(windows)")
        let popupDepth = try XCTUnwrap(windows.firstIndex(of: popup.windowNumber), "\(windows)")
        XCTAssertLessThan(sheetDepth, popupDepth, "window levels \(sheet.level.rawValue), \(popup.level.rawValue)")
        XCTAssertTrue(popup.ignoresMouseEvents)
        XCTAssertEqual(native.popover.behavior, .applicationDefined)
        // The `manual` one stays open beneath the modal, as HTML's `showModal` leaves it.
        XCTAssertEqual(p.openTopLayer.frames.map { $0.0 }, [painted.id, pop.id, dialog.id])
        XCTAssertEqual(p.openTopLayer.modal, 2)
        XCTAssertTrue(p.dialogs.focusOwner(sheet) === (try f.node("edit")).field)
        clicksArriveAsInTheKeyWindow()
        let reply = f.session.agentInstance.tap(["id": Int(try f.node("edit").id)])
        XCTAssertNil(reply["error"], "\(reply)")
        mouseClick(NSPoint(x: 10, y: 10), in: f.window).forEach(NSApp.sendEvent)
        XCTAssertTrue(native.popover.isShown && f.window.attachedSheet === sheet)

        escape(in: sheet, presenter: p)
        f.settle()
        XCTAssertNil(f.window.attachedSheet)
        XCTAssertTrue(native.popover.isShown && p.menus.isOpen(pop))
        XCTAssertTrue(p.dialogs.focusOwner(popup) === previous)
        XCTAssertEqual((previous.currentEditor() as? NSTextView)?.selectedRange(), range)
        XCTAssertEqual(native.popover.behavior, .transient)
        XCTAssertFalse(popup.ignoresMouseEvents)
        mouseClick(NSPoint(x: 10, y: 10), in: f.window).forEach(NSApp.sendEvent)
        waitFor("the native popover closes") { !native.popover.isShown && !p.menus.isOpen(pop) }
        XCTAssertNil(f.window.attachedSheet)

        try f.press("open")
        let outgoing = try XCTUnwrap(p.menus.windowed.first), outgoingWindow = try XCTUnwrap(outgoing.window)
        try f.press("show")
        XCTAssertNotNil(f.window.attachedSheet)
        let invoker = try f.node("open")
        do {
            SheetTransitions.batchBegan()
            defer { SheetTransitions.batchEnded() }
            p.menus.close(pop)
            XCTAssertFalse(p.menus.isOpen(pop))
            XCTAssertTrue(p.hosts(outgoingWindow), "the pending native window still belongs to the session")
            p.menus.show(pop, from: invoker)
        }
        f.settle()
        let reopened = try XCTUnwrap(p.menus.windowed.first)
        waitFor("the old popover and sheet leave") { f.window.attachedSheet == nil && !outgoing.popover.isShown }
        XCTAssertFalse(p.menus.leaving.contains { $0 === outgoing })
        XCTAssertFalse(reopened === outgoing)
        XCTAssertTrue(pop.superview === reopened.content)
        XCTAssertFalse(pop.isDescendant(of: outgoing.content))
        XCTAssertEqual(p.openTopLayer.frames.map { $0.0 }, [painted.id, pop.id])
    }

    func testTheNativePopoverAndSheetExchangeTheKeyWindow() throws {
        let f = try SheetFixture(page: Self.popoverDialogPage)
        defer { f.close() }
        f.presenter.menus.painted = false
        f.presenter.dialogs.painted = false
        NSApp.setActivationPolicy(.accessory)
        f.window.setFrameOrigin(NSPoint(x: 120, y: 100))
        NSApp.activate(ignoringOtherApps: true)
        f.window.makeKeyAndOrderFront(nil)
        pump(5) { f.window.isKeyWindow && NSApp.isActive }
        try XCTSkipUnless(f.window.isKeyWindow && NSApp.isActive, "this process cannot bring a window to the front and make it key")

        try f.press("open")
        let native = try XCTUnwrap(f.presenter.menus.windowed.first), popup = try XCTUnwrap(native.window)
        pump(5) { popup.isKeyWindow }
        XCTAssertTrue(popup.isKeyWindow)
        try f.press("show")
        let sheet = try XCTUnwrap(f.window.attachedSheet)
        pump(5) { sheet.isKeyWindow }
        XCTAssertTrue(sheet.isKeyWindow)
        XCTAssertTrue(native.popover.isShown)
        key(53, "\u{1b}", in: f)
        pump(5) { popup.isKeyWindow }
        XCTAssertTrue(popup.isKeyWindow)
        XCTAssertNil(f.window.attachedSheet)
        XCTAssertTrue(native.popover.isShown)
    }

    func testTheNativePopoverAndAlertExchangeTheKeyWindow() throws {
        let f = try SheetFixture(page: """
        component Probe
          view
            column padding=20 gap=12
              button testId="open" popovertarget="pop"
                text "Open"
              column id="pop" testId="pop" popover="auto" padding=16 gap=8 width=220
                input testId="previous" value="previous" width=180
                button testId="show" command="show-modal" commandfor="confirm"
                  text "Show"
                dialog id="confirm" testId="confirm" role="alertdialog"
                  text "Continue editing?"
                  button command="close" commandfor="confirm"
                    text "OK"
        """)
        defer { f.close() }
        let p = f.presenter
        p.menus.painted = false
        p.dialogs.painted = false
        NSApp.setActivationPolicy(.accessory)
        f.window.setFrameOrigin(NSPoint(x: 120, y: 100))
        NSApp.activate(ignoringOtherApps: true)
        f.window.makeKeyAndOrderFront(nil)
        pump(5) { f.window.isKeyWindow && NSApp.isActive }
        let hasKeyWindow = f.window.isKeyWindow && NSApp.isActive
        if !hasKeyWindow { f.window.orderFrontRegardless() }

        try f.press("open")
        let native = try XCTUnwrap(p.menus.windowed.first), popup = try XCTUnwrap(native.window)
        let previous = try XCTUnwrap(try f.node("previous").field)
        let dialog = try f.node("confirm")
        if hasKeyWindow {
            pump(5) { popup.isKeyWindow }
            XCTAssertTrue(popup.isKeyWindow)
        }
        XCTAssertTrue(popup.makeFirstResponder(previous))
        try f.press("show")
        XCTAssertTrue(p.alerts.isOpen(dialog))
        let alert = try XCTUnwrap(p.alerts.presented?.alert)
        XCTAssertTrue(f.window.attachedSheet === alert.window)
        XCTAssertEqual(p.openTopLayer.frames.map { $0.0 }, [try f.node("pop").id, dialog.id])
        XCTAssertEqual(p.openTopLayer.modal, 1)
        if hasKeyWindow {
            pump(5) { alert.window.isKeyWindow }
            XCTAssertTrue(alert.window.isKeyWindow)
            let windows = try XCTUnwrap(NSWindow.windowNumbers(options: [])?.map(\.intValue))
            // AppKit shows the alert in a window of its own making, not `alert.window`: the front window is not the popover's.
            let popupDepth = try XCTUnwrap(windows.firstIndex(of: popup.windowNumber), "\(windows)")
            XCTAssertGreaterThan(popupDepth, 0, "the alert stands in front of the popover: \(windows)")
        }
        XCTAssertTrue(native.popover.isShown)
        XCTAssertTrue(popup.ignoresMouseEvents)
        XCTAssertEqual(native.popover.behavior, .applicationDefined)

        alert.buttons[0].performClick(nil)
        XCTAssertTrue(p.dialogs.focusOwner(popup) === previous)
        XCTAssertTrue(native.popover.isShown)
        XCTAssertFalse(popup.ignoresMouseEvents)
        XCTAssertEqual(native.popover.behavior, .transient)
        try XCTSkipUnless(hasKeyWindow, "this process cannot make a window key to check WindowServer order and key-window return")
        pump(5) { popup.isKeyWindow }
        XCTAssertTrue(popup.isKeyWindow)
    }
}
#endif
