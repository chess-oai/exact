#if os(macOS)
import AppKit
import XCTest
@testable import ExactKit
@testable import ExactNavigation

/// Issue #3769: on macOS, Escape, Command-period, refused backdrop clicks, and
/// agent `back` on a presented route whose dismissal is refused (`closedby="none"`
/// or a disabled `navigationBack` control) keep the sheet or popover open and
/// fire the route's `cancel` handler so it can present a save/discard alert over it.
final class ModalCancelMacTests: XCTestCase {
    static let page = """
    component EditProof
      state screen = "home"
      state dirty = true
      state backDisabled = false
      state cancels = 0
      state closed = 0
      action open(s: string)
        screen = s
      action setDirty(v: bool)
        dirty = v
      action setBackDisabled(v: bool)
        backDisabled = v
      action askToSave
        cancels = cancels + 1
        showModal("discard")
      action discardChanges
        dirty = false
        closed = closed + 1
        screen = "home"
      action closeClean
        closed = closed + 1
        screen = "home"
      view
        column testId="root" navigationKey=screen navigationBack="back" width="100%" height="100%" position="relative"
          column navigationKey="home" testId="home" position="absolute" inset=0 padding=20 gap=12
            row gap=8
              button id="pop-anchor" testId="open-edit" press=open("edit")
                text "Edit"
              button testId="open-pop" press=open("pop")
                text "Popover"
              button testId="make-clean" press=setDirty(false)
                text "Clean"
              button testId="make-dirty" press=setDirty(true)
                text "Dirty"
              button testId="disable-back" press=setBackDisabled(true)
                text "Disable Back"
              button testId="enable-back" press=setBackDisabled(false)
                text "Enable Back"
            text `cancels=${cancels} closed=${closed} screen=${screen}` testId="status"
          if screen == "edit"
            column navigationKey="edit" navigationPresentation="modal" closedby=(dirty ? "none" : "any") cancel=askToSave testId="edit" position="absolute" inset=0
              header display="flex" align-items="center" justify-content="space-between" padding="8px 16px"
                button id="back" press=closeClean disabled=backDisabled testId="edit-back"
                  text "Cancel"
                text "Edit Note" role="heading"
              column padding=20 width=320 height=120
                text "Editing draft"
          if screen == "pop"
            column navigationKey="pop" navigationPresentation="popover" navigationPopoverAnchor="pop-anchor" closedby=(dirty ? "none" : "closerequest") cancel=askToSave testId="pop" padding=12 width=240 height=100
              header display="flex" align-items="center" justify-content="space-between"
                button id="back" press=closeClean testId="pop-back"
                  text "Close"
                text "Quick Edit" role="heading"
          dialog id="discard" role="alertdialog" aria-label="Discard changes?"
            text "Your edits will be lost."
            button press=discardChanges destructive=true commandfor="discard" command="close" testId="confirm-discard"
              text "Discard"
            button commandfor="discard" command="close" testId="confirm-keep"
              text "Keep editing"
    """

    private var fixture: SheetFixture?
    override func tearDown() { fixture?.close(); fixture = nil; super.tearDown() }

    private func make() throws -> SheetFixture {
        let f = try SheetFixture(page: Self.page, size: CGSize(width: 900, height: 640))
        fixture = f
        return f
    }

    private func sendCloseKey(_ code: UInt16, _ chars: String, _ flags: NSEvent.ModifierFlags = [], in window: NSWindow, f: SheetFixture) -> Bool {
        let event = NSEvent.keyEvent(
            with: .keyDown, location: .zero, modifierFlags: flags,
            timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
            context: nil, characters: chars, charactersIgnoringModifiers: chars,
            isARepeat: false, keyCode: code
        )!
        let taken = f.presenter.routeKey(event, focused: true, in: window)
        f.settle()
        return taken
    }

    private func clickBehind(_ f: SheetFixture) -> Bool {
        var taken = false
        for type in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
            let click = NSEvent.mouseEvent(
                with: type, location: NSPoint(x: 30, y: 30), modifierFlags: [], timestamp: 0,
                windowNumber: f.window.windowNumber, context: nil, eventNumber: 3, clickCount: 1,
                pressure: type == .leftMouseDown ? 1 : 0
            )!
            taken = f.presenter.dialogs.pointer(click) || taken
        }
        f.settle()
        return taken
    }

    func testEscapeAndCommandPeriodOnRefusedModalSheetFireCancelAndOpenAlert() throws {
        let f = try make(), p = f.presenter
        try f.press("open-edit")
        let sheetWindow = try XCTUnwrap(f.window.attachedSheet)

        // Escape on closedby="none" modal sheet keeps the sheet open and opens the alert over it.
        XCTAssertTrue(sendCloseKey(53, "\u{1b}", in: sheetWindow, f: f))
        XCTAssertNotNil(f.window.attachedSheet, "the edit sheet stays open while asking")
        XCTAssertNotNil(p.alerts.modal, "cancel handler opened the discard alert over the sheet")
        XCTAssertTrue(f.status.contains("cancels=1 closed=0 screen=edit"), f.status)

        // Dismissing the alert keeps the edit sheet open.
        XCTAssertTrue(p.alerts.key("Escape"))
        f.settle()
        XCTAssertNil(p.alerts.modal)
        XCTAssertNotNil(f.window.attachedSheet)

        // Command-period fires cancel again while still dirty.
        XCTAssertTrue(sendCloseKey(47, ".", .command, in: sheetWindow, f: f))
        XCTAssertNotNil(p.alerts.modal)
        XCTAssertTrue(f.status.contains("cancels=2 closed=0 screen=edit"), f.status)

        // Choosing "Discard" closes the alert and leaves the edit sheet.
        XCTAssertEqual(p.alerts.click(try f.node("confirm-discard")), true)
        f.settle()
        XCTAssertNil(p.alerts.modal)
        XCTAssertNil(f.window.attachedSheet)
        XCTAssertTrue(f.status.contains("cancels=2 closed=1 screen=home"), f.status)
    }

    func testCleanSheetClosesWithoutCancelAndDisabledBackFiresCancel() throws {
        let f = try make(), p = f.presenter
        try f.press("make-clean")
        try f.press("open-edit")
        let cleanSheet = try XCTUnwrap(f.window.attachedSheet)

        // Clean sheet (closedby="any", enabled back): Escape dismisses without firing cancel.
        XCTAssertTrue(sendCloseKey(53, "\u{1b}", in: cleanSheet, f: f))
        XCTAssertNil(f.window.attachedSheet)
        XCTAssertNil(p.alerts.modal)
        XCTAssertTrue(f.status.contains("cancels=0 closed=1 screen=home"), f.status)

        // Disabled navigationBack with closedby="any": Escape, click-behind, and agent back fire cancel.
        try f.press("disable-back")
        try f.press("open-edit")
        let lockedSheet = try XCTUnwrap(f.window.attachedSheet)

        XCTAssertTrue(sendCloseKey(53, "\u{1b}", in: lockedSheet, f: f))
        XCTAssertNotNil(p.alerts.modal)
        XCTAssertTrue(f.status.contains("cancels=1 closed=1 screen=edit"), f.status)
        XCTAssertTrue(p.alerts.key("Escape"))
        f.settle()

        XCTAssertTrue(clickBehind(f))
        XCTAssertNotNil(p.alerts.modal)
        XCTAssertTrue(f.status.contains("cancels=2 closed=1 screen=edit"), f.status)
        XCTAssertTrue(p.alerts.key("Escape"))
        f.settle()

        XCTAssertEqual(p.navigationHost.agentBack()?.refused, "its navigationBack control is disabled or has no press handler")
        f.settle()
        XCTAssertNotNil(p.alerts.modal)
        XCTAssertTrue(f.status.contains("cancels=3 closed=1 screen=edit"), f.status)
    }

    func testEscapeOnClosedbyNonePopoverRouteFiresCancel() throws {
        let f = try make(), p = f.presenter
        f.window.orderFront(nil)
        f.settle()
        try f.press("open-pop")
        let popWindow = try XCTUnwrap(p.navigationHost.popoverWindow)
        XCTAssertTrue(sendCloseKey(53, "\u{1b}", in: popWindow, f: f))
        XCTAssertNotNil(p.navigationHost.routePopover, "closedby=none popover stays open")
        XCTAssertNotNil(p.alerts.modal, "cancel opened the discard alert")
        XCTAssertTrue(f.status.contains("cancels=1 closed=0 screen=pop"), f.status)
    }
}
#endif
