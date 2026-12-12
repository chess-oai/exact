#if os(macOS)
import AppKit
import XCTest
@testable import ExactKit

/// `#2782` item 4 (LLP 1021 §4): macOS `dialog` `cancel=` synchronous `preventDefault()`
/// on Escape, Command-period, backdrop click (`closedby="any"`), `NSAlert` Escape,
/// and agent `back`.
final class DialogCancelMacTests: XCTestCase {
    private var window: NSWindow!
    private weak var presenter: Presenter?
    private var sessions: [ExactSession] = []

    override func setUp() {
        super.setUp()
        keyboardNavigation(true)
    }

    override func tearDown() {
        presenter?.dialogs.reset()
        presenter?.alerts.reset()
        for session in sessions { session.destroy() }
        sessions.removeAll()
        window?.close()
        window = nil
        super.tearDown()
    }

    private var front: NSWindow { presenter?.dialogs.active?.window ?? window }

    private func turn() {
        let done = expectation(description: "main turn")
        DispatchQueue.main.async { done.fulfill() }
        wait(for: [done], timeout: 2)
    }

    private func key(_ code: UInt16, modifiers: NSEvent.ModifierFlags = [], character: String = "", ignoring: String? = nil) -> NSEvent {
        NSEvent.keyEvent(
            with: .keyDown, location: .zero, modifierFlags: modifiers, timestamp: 0,
            windowNumber: front.windowNumber, context: nil, characters: character,
            charactersIgnoringModifiers: ignoring ?? character, isARepeat: false, keyCode: code
        )!
    }

    private func dialogFixture(painted: Bool = true, closedby: String = "closerequest") -> Presenter {
        _ = NSApplication.shared
        let p = Presenter()
        presenter = p
        p.dialogs.painted = painted
        p.menus.painted = painted
        window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 500, height: 400),
                          styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = p.viewport
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "button", "props": ["id": "opener", "commandfor": "form", "command": "show-modal"]],
            ["op": "create", "id": 3, "kind": "view", "props": ["semanticTag": "dialog", "id": "form", "closedby": closedby], "handlers": ["cancel", "close"]],
            ["op": "create", "id": 4, "kind": "input", "props": ["value": "draft", "autofocus": "true"]],
            ["op": "create", "id": 5, "kind": "button", "props": ["commandfor": "form", "command": "close"]],
            ["op": "children", "id": 1, "ids": [2, 3]],
            ["op": "children", "id": 3, "ids": [4, 5]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 500, "h": 400],
            ["op": "frame", "id": 2, "x": 10, "y": 10, "w": 80, "h": 30],
            ["op": "frame", "id": 3, "x": 0, "y": 0, "w": 240, "h": 150],
            ["op": "frame", "id": 4, "x": 10, "y": 10, "w": 200, "h": 30],
            ["op": "frame", "id": 5, "x": 10, "y": 80, "w": 80, "h": 30],
        ]))
        return p
    }

    func testEscapeAndCommandPeriodRespectPreventDefault() throws {
        for painted in [true, false] {
            let p = dialogFixture(painted: painted)
            let opener = try XCTUnwrap(p.views[2]), dialog = try XCTUnwrap(p.views[3])
            var prevent = true
            var events: [String] = []
            p.onCancel = { [unowned p] id in
                events.append("cancel \(id)")
                if prevent { p.defaultPrevented = true }
            }
            p.onClose = { events.append("close \($0)") }

            window.makeFirstResponder(opener)
            p.dialogCommand("showModal", "form")
            XCTAssertTrue(p.dialogs.active === dialog, "painted=\(painted)")

            // Escape prevented: stays open, no close event.
            XCTAssertTrue(p.dialogs.key(key(53)))
            turn()
            XCTAssertTrue(p.dialogs.active === dialog, "Escape prevented must keep dialog open (painted=\(painted))")
            XCTAssertEqual(events, ["cancel 3"])

            // Command-period prevented: stays open, no close event.
            XCTAssertTrue(p.dialogs.key(key(47, modifiers: .command, character: ".")))
            turn()
            XCTAssertTrue(p.dialogs.active === dialog, "Cmd-. prevented must keep dialog open (painted=\(painted))")
            XCTAssertEqual(events, ["cancel 3", "cancel 3"])

            // Unprevented Escape: fires cancel then close, closes dialog and restores focus.
            prevent = false
            events = []
            XCTAssertTrue(p.dialogs.key(key(53)))
            turn()
            XCTAssertNil(p.dialogs.active, "unprevented Escape closes dialog (painted=\(painted))")
            XCTAssertEqual(events, ["cancel 3", "close 3"])

            p.dialogs.reset()
            window.close()
        }
    }

    func testBackdropClickRespectsDynamicClosedbyAndPreventDefault() throws {
        let p = dialogFixture(painted: true, closedby: "closerequest")
        let dialog = try XCTUnwrap(p.views[3])
        var prevent = true
        var events: [String] = []
        p.onCancel = { [unowned p] id in
            events.append("cancel \(id)")
            if prevent { p.defaultPrevented = true }
        }
        p.onClose = { events.append("close \($0)") }

        p.dialogCommand("showModal", "form")
        XCTAssertTrue(p.dialogs.active === dialog)

        // Under closerequest, outside click does nothing.
        p.dialogs.outside()
        turn()
        XCTAssertTrue(p.dialogs.active === dialog)
        XCTAssertEqual(events, [])

        // Switch dynamically to closedby="any" with preventDefault: fires cancel, stays open.
        p.apply(wireBatch([["op": "props", "id": 3, "set": ["closedby": "any"], "clear": []]]))
        p.dialogs.outside()
        turn()
        XCTAssertTrue(p.dialogs.active === dialog)
        XCTAssertEqual(events, ["cancel 3"])

        // Switch dynamically to closedby="none": neither outside nor Escape fires cancel.
        p.apply(wireBatch([["op": "props", "id": 3, "set": ["closedby": "none"], "clear": []]]))
        events = []
        p.dialogs.outside()
        XCTAssertTrue(p.dialogs.key(key(53)))
        turn()
        XCTAssertTrue(p.dialogs.active === dialog)
        XCTAssertEqual(events, [])

        // Back to closedby="any" without preventDefault: fires cancel then close.
        p.apply(wireBatch([["op": "props", "id": 3, "set": ["closedby": "any"], "clear": []]]))
        prevent = false
        p.dialogs.outside()
        turn()
        XCTAssertNil(p.dialogs.active)
        XCTAssertEqual(events, ["cancel 3", "close 3"])
    }

    func testCloseCommandFiresNoCancelAndCancelSelfCloseOrReopenIsSafe() throws {
        let p = dialogFixture(painted: true, closedby: "any")
        let dialog = try XCTUnwrap(p.views[3])
        var events: [String] = []
        var mode = "plain"
        p.onCancel = { [unowned p] id in
            events.append("cancel \(id)")
            switch mode {
            case "close":
                p.dialogCommand("close", "form")
            case "close-and-prevent":
                p.dialogCommand("close", "form")
                p.defaultPrevented = true
            case "reopen":
                p.dialogCommand("close", "form")
                p.dialogCommand("showModal", "form")
            default:
                break
            }
        }
        p.onClose = { events.append("close \($0)") }

        // close(id) fires no cancel.
        p.dialogCommand("showModal", "form")
        p.dialogCommand("close", "form")
        turn()
        XCTAssertNil(p.dialogs.active)
        XCTAssertEqual(events, ["close 3"])

        // cancel calling close(id) without preventDefault closes once with one close.
        events = []; mode = "close"
        p.dialogCommand("showModal", "form")
        XCTAssertTrue(p.dialogs.key(key(53)))
        turn()
        XCTAssertNil(p.dialogs.active)
        XCTAssertEqual(events, ["cancel 3", "close 3"])

        // cancel calling close(id) with preventDefault closes once with one close.
        events = []; mode = "close-and-prevent"
        p.dialogCommand("showModal", "form")
        XCTAssertTrue(p.dialogs.key(key(53)))
        turn()
        XCTAssertNil(p.dialogs.active)
        XCTAssertEqual(events, ["cancel 3", "close 3"])

        // cancel closing and immediately reopening keeps the replacement opening open.
        events = []; mode = "reopen"
        p.dialogCommand("showModal", "form")
        XCTAssertTrue(p.dialogs.key(key(53)))
        turn()
        XCTAssertTrue(p.dialogs.active === dialog, "replacement opening must remain open")
        XCTAssertEqual(events, ["cancel 3", "close 3"])
    }

    func testNSAlertEscapeRespectsPreventDefault() throws {
        _ = NSApplication.shared
        let p = Presenter()
        presenter = p
        window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 420, height: 300),
                          styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = p.viewport
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 3, "kind": "view", "props": ["id": "ask", "semanticTag": "dialog", "accessibilityRole": "alertdialog", "accessibilityLabel": "Discard draft?"], "handlers": ["cancel", "close"]],
            ["op": "create", "id": 5, "kind": "text", "props": ["text": "Changes will be lost."]],
            ["op": "create", "id": 10, "kind": "button", "props": ["commandfor": "ask", "command": "close", "destructive": "true"], "handlers": ["press"]],
            ["op": "create", "id": 20, "kind": "text", "props": ["text": "Discard"]],
            ["op": "create", "id": 30, "kind": "button", "props": ["commandfor": "ask", "command": "close"]],
            ["op": "create", "id": 40, "kind": "text", "props": ["text": "Cancel"]],
            ["op": "children", "id": 1, "ids": [3]],
            ["op": "children", "id": 3, "ids": [5, 10, 30]],
            ["op": "children", "id": 10, "ids": [20]],
            ["op": "children", "id": 30, "ids": [40]],
            ["op": "roots", "ids": [1]],
        ]))

        var prevent = true
        var events: [String] = []
        p.onCancel = { [unowned p] id in
            events.append("cancel \(id)")
            if prevent { p.defaultPrevented = true }
        }
        p.onClose = { events.append("close \($0)") }

        p.dialogCommand("showModal", "ask")
        XCTAssertNotNil(p.alerts.presented)

        // Escape prevented keeps NSAlert open.
        XCTAssertTrue(p.alerts.key("Escape"))
        turn()
        XCTAssertNotNil(p.alerts.presented, "prevented Escape must keep NSAlert open")
        XCTAssertEqual(events, ["cancel 3"])

        // Unprevented Escape fires cancel before close and ends NSAlert.
        prevent = false
        events = []
        XCTAssertTrue(p.alerts.key("Escape"))
        turn()
        turn()
        XCTAssertNil(p.alerts.presented)
        XCTAssertEqual(events, ["cancel 3", "close 3"])

        // Clicking Cancel button fires close alone (no cancel).
        events = []
        p.dialogCommand("showModal", "ask")
        XCTAssertEqual(p.alerts.click(try XCTUnwrap(p.views[30])), true)
        turn()
        turn()
        XCTAssertNil(p.alerts.presented)
        XCTAssertEqual(events, ["close 3"])
    }

    func testCompiledContractSessionHonoursCancelPreventDefaultAndConfirmFlow() throws {
        _ = NSApplication.shared
        let root = URL(fileURLWithPath: #filePath).deletingLastPathComponent().appendingPathComponent("../../../..").standardizedFileURL
        let stem = "target/dialog-cancel-mac-\(UUID().uuidString)"
        let source = root.appendingPathComponent("\(stem).contract")
        let plan = root.appendingPathComponent("\(stem).plan")
        defer {
            try? FileManager.default.removeItem(at: source)
            try? FileManager.default.removeItem(at: plan)
        }
        let contract = """
        component App
          state dirty = true
          state log = ""
          action openEditor
            showModal("editor")
          action onCancel
            log = `${log}cancel:${dirty}|`
            if dirty
              preventDefault()
              showModal("confirm")
          action onClose
            log = `${log}close|`
          action discard
            dirty = false
            close("editor")
          action markClean
            dirty = false
          view
            column
              button testId="open" press=openEditor
                text "Open"
              button testId="clean" press=markClean
                text "Clean"
              text testId="log" log
              dialog id="editor" testId="editor" closedby="any" cancel=onCancel close=onClose
                input testId="draft" value="unsaved"
                button testId="close-btn" commandfor="editor" command="close"
                  text "Done"
              dialog id="confirm" role="alertdialog" aria-label="Unsaved changes"
                text "Discard your draft?"
                button testId="discard" press=discard commandfor="confirm" command="close" destructive=true
                  text "Discard"
                button testId="keep" commandfor="confirm" command="close"
                  text "Keep Editing"
        """
        try contract.write(to: source, atomically: true, encoding: .utf8)
        let compiler = Process()
        compiler.executableURL = URL(fileURLWithPath: try XCTUnwrap(ProcessInfo.processInfo.environment["EXACT_CONTRACT"]))
        compiler.arguments = ["build", source.path, "-o", plan.path]
        try compiler.run()
        compiler.waitUntilExit()
        XCTAssertEqual(compiler.terminationStatus, 0)

        let session = ExactApp.shared.makeSession(label: "dialog-cancel-mac")
        sessions.append(session)
        let p = session.presenter
        presenter = p
        p.dialogs.painted = true
        p.menus.painted = true
        window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 480, height: 360),
                          styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = p.viewport
        XCTAssertNil(session.boot(plan: try Data(contentsOf: plan), size: CGSize(width: 480, height: 360)).error)

        let editor = try XCTUnwrap(p.views.values.first { $0.props["testId"] == "editor" })
        let logNode = try XCTUnwrap(p.views.values.first { $0.props["testId"] == "log" })
        let discard = try XCTUnwrap(p.views.values.first { $0.props["testId"] == "discard" })
        let keep = try XCTUnwrap(p.views.values.first { $0.props["testId"] == "keep" })
        XCTAssertEqual(editor.props["cancelableCancel"], "true")

        p.dialogCommand("showModal", "editor")
        XCTAssertTrue(p.dialogs.active === editor)

        // Escape while dirty: cancel calls preventDefault() + showModal("confirm"), editor stays open.
        XCTAssertTrue(p.dialogs.key(key(53)))
        turn()
        XCTAssertTrue(p.dialogs.active === editor, "editor stays open behind confirmation")
        XCTAssertNotNil(p.alerts.presented, "confirmation alert opens over editor")
        XCTAssertEqual(logNode.paragraphText, "cancel:true|")

        // Keep editing dismisses only confirmation; editor stays open.
        XCTAssertEqual(p.alerts.click(keep), true)
        turn(); turn()
        XCTAssertNil(p.alerts.presented)
        XCTAssertTrue(p.dialogs.active === editor)
        XCTAssertEqual(logNode.paragraphText, "cancel:true|")

        // Agent `back` while dirty dispatches cancel and keeps editor open.
        XCTAssertEqual(Agent(session: session).back()["back"] as? String, "dialog")
        turn()
        XCTAssertTrue(p.dialogs.active === editor)
        XCTAssertNotNil(p.alerts.presented)
        XCTAssertEqual(logNode.paragraphText, "cancel:true|cancel:true|")
        XCTAssertEqual(p.alerts.click(keep), true)
        turn(); turn()
        XCTAssertNil(p.alerts.presented)

        // Backdrop click while dirty also vetoes and opens confirmation.
        p.dialogs.outside()
        turn()
        XCTAssertTrue(p.dialogs.active === editor)
        XCTAssertNotNil(p.alerts.presented)
        XCTAssertEqual(logNode.paragraphText, "cancel:true|cancel:true|cancel:true|")

        // Discard calls close("editor"): closes once with one close and no extra cancel.
        XCTAssertEqual(p.alerts.click(discard), true)
        turn(); turn()
        XCTAssertNil(p.alerts.presented)
        XCTAssertNil(p.dialogs.active)
        XCTAssertEqual(logNode.paragraphText, "cancel:true|cancel:true|cancel:true|close|")

        // Reopen while clean: Escape closes cleanly (cancel then close).
        p.dialogCommand("showModal", "editor")
        XCTAssertTrue(p.dialogs.active === editor)
        XCTAssertTrue(p.dialogs.key(key(53)))
        turn()
        XCTAssertNil(p.dialogs.active)
        XCTAssertEqual(logNode.paragraphText, "cancel:true|cancel:true|cancel:true|close|cancel:false|close|")
    }
}
#endif
