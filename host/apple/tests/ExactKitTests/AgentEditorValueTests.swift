import XCTest
@testable import ExactKit
#if os(macOS)
import AppKit
#else
import UIKit
#endif

/// The agent's tree reads a field's editor, as the web's reads `input.value`
/// (`Agent.editorValued`): after an edit the app's `input` action did not
/// assign, the bound value is not what the field shows.
final class AgentEditorValueTests: XCTestCase {
    @MainActor func testAFieldsRowHasItsEditorsTextAfterAnEditTheAppDidNotAssign() throws {
        #if os(macOS)
        _ = NSApplication.shared
        #endif
        let session = ExactApp.shared.makeSession(label: "editor-value")
        defer { session.destroy() }
        let p = session.presenter
        let bounds = CGRect(x: 0, y: 0, width: 300, height: 240)
        #if os(macOS)
        let window = NSWindow(contentRect: bounds, styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = ExactView(session: session)
        defer { window.makeFirstResponder(nil); window.close() }
        #else
        let window = UIWindow(frame: bounds)
        window.addSubview(p.viewport)
        p.viewport.frame = bounds
        window.makeKeyAndVisible()
        defer { window.endEditing(true); window.isHidden = true }
        #endif
        // A `textarea` has no password type in HTML: the runner shows its text, whatever its `type`.
        let fields: [(id: Int, kind: String, type: String)] = [(2, "input", "text"), (3, "textarea", "password"), (4, "input", "search"), (5, "input", "password")]
        var ops: [[String: Any]] = [["op": "create", "id": 1, "kind": "view"]]
        for (at, field) in fields.enumerated() {
            ops.append(["op": "create", "id": field.id, "kind": field.kind, "props": ["value": "A", "type": field.type], "handlers": ["input"]])
            ops.append(["op": "frame", "id": field.id, "x": 10, "y": 10 + 50 * at, "w": 200, "h": 40])
        }
        ops += [["op": "children", "id": 1, "ids": fields.map(\.id)], ["op": "roots", "ids": [1]], ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 300, "h": 240]]
        p.apply(wireBatch(ops))
        p.onInput = { _, _ in } // the app hears each edit and assigns nothing
        let agent = Agent(session: session)
        // The runner's rows: the bound value, a password input's masked. The last two have no editor: a view's, and a node's with no view.
        let rows: [[String: Any]] = fields.map { ["id": $0.id, "type": "TextInput", "props": ["value": $0.id == 5 ? "•••" : "A"]] }
            + [1, 9].map { ["id": $0, "type": "TextInput", "props": ["value": "A"]] }
        func values() throws -> [String] {
            try XCTUnwrap(agent.decorateTree(["nodes": rows])["nodes"] as? [[String: Any]]).map { try XCTUnwrap(($0["props"] as? [String: Any])?["value"] as? String) }
        }
        XCTAssertEqual(try values(), ["A", "A", "A", "•••", "A", "A"])
        for field in fields { try Self.type("abc", in: try XCTUnwrap(p.views[UInt32(field.id)]), window) }
        XCTAssertEqual(try values(), ["abc", "abc", "abc", "•••", "A", "A"])
        XCTAssertEqual(fields.map { p.views[UInt32($0.id)]?.props["value"] }, ["A", "A", "A", "A"], "the bound values stand")
        // An input method's marked text is in the value, as it is in `input.value`.
        for field in fields.prefix(2) {
            let node = try XCTUnwrap(p.views[UInt32(field.id)])
            try Self.type("abc", in: node, window, marking: "に")
            XCTAssertEqual(try values()[field.id - 2], "abcに", field.kind)
            XCTAssertTrue(node.fieldComposing, field.kind)
        }
        try Self.type("", in: try XCTUnwrap(p.views[5]), window)
        XCTAssertEqual(try values()[3], "", "an emptied password has no mask")
        #if os(iOS)
        // UIKit's field standing in for the input (a navigation bar's search field, a prompt's) is the editor.
        let standIn = UITextField()
        standIn.text = "bar"
        p.views[4]?.headerField = standIn
        XCTAssertEqual(try values()[2], "bar")
        #endif
    }

    /// `text` typed over the whole of `node`'s editor, then `marking` as an
    /// input method's marked text at its end.
    #if os(macOS)
    @MainActor fileprivate static func type(_ text: String, in node: NodeView, _ window: NSWindow, marking: String? = nil) throws {
        XCTAssertTrue(window.makeFirstResponder(try XCTUnwrap(node.field ?? node.textArea)))
        let editor = try XCTUnwrap(window.firstResponder as? NSTextView)
        editor.selectAll(nil)
        editor.insertText(text, replacementRange: editor.selectedRange())
        if let marking { editor.setMarkedText(marking, selectedRange: NSRange(location: marking.utf16.count, length: 0), replacementRange: NSRange(location: NSNotFound, length: 0)) }
    }
    #else
    @MainActor fileprivate static func type(_ text: String, in node: NodeView, _ window: UIWindow, marking: String? = nil) throws {
        let input: UITextInput & UIResponder = try XCTUnwrap(node.field ?? node.textArea)
        XCTAssertTrue(input.becomeFirstResponder())
        input.selectedTextRange = input.textRange(from: input.beginningOfDocument, to: input.endOfDocument)
        if text.isEmpty { input.deleteBackward() } else { input.insertText(text) }
        if let marking { input.setMarkedText(marking, selectedRange: NSRange(location: marking.utf16.count, length: 0)) }
        if node.field != nil { node.fieldChanged() } // a field sends its control event only for a keyboard's edit
    }
    #endif
}

/// The session's state and saved trace mask text from unbound password editors.
/// The clipboard's and an alert prompt's `type` replies mask the field's value.
final class AgentPasswordStateTests: XCTestCase {
    @MainActor func testStateMasksTextStoredByAnUnboundPasswordField() throws {
        let plan = try fixturePlan("AGENT_PASSWORD_STATE")
        #if os(macOS)
        _ = NSApplication.shared
        #endif
        let session = ExactApp.shared.makeSession(label: "agent-password-state")
        defer { session.destroy() }
        let bounds = CGRect(x: 0, y: 0, width: 300, height: 240)
        #if os(macOS)
        let window = NSWindow(contentRect: bounds, styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = ExactView(session: session)
        window.orderFront(nil)
        defer { window.makeFirstResponder(nil); window.close() }
        #else
        let window = UIWindow(frame: bounds)
        window.addSubview(session.presenter.viewport)
        session.presenter.viewport.frame = bounds
        window.makeKeyAndVisible()
        defer { window.endEditing(true); window.isHidden = true }
        #endif
        XCTAssertNil(session.boot(plan: plan, size: bounds.size).error)
        let presenter = session.presenter, agent = Agent(session: session)
        func node(_ name: String) throws -> NodeView {
            try XCTUnwrap(presenter.views.values.first { $0.props["testId"] == name })
        }
        func state(_ reveal: Bool) throws -> [String: String] {
            let reply = session.agent("""
            {"op":"state","reveal":\(reveal),"passwords":["visible"]}
            """)
            let object = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(reply.utf8)) as? [String: Any])
            return try XCTUnwrap(object["slots"] as? [String: String])
        }
        let field = try node("pw")
        try AgentEditorValueTests.type("hunter2", in: field, window)
        XCTAssertNil(field.props["value"])
        let masked = ["secret": "•••", "bound": "•••", "displayed": "•••", "publicText": "visible"]
        XCTAssertEqual(try state(false), masked)
        XCTAssertEqual(try state(true), ["secret": "hunter2", "bound": "pa\nss", "displayed": "pass", "publicText": "visible"])
        let trace = try XCTUnwrap(session.traceSnapshot()["state"] as? [String: Any])
        XCTAssertEqual(trace["slots"] as? [String: String], masked)
        XCTAssertEqual(agent.clipboardType(field, "copy", nil)["value"] as? String, "•••")

        #if os(macOS)
        // Host-appended `window.title` is masked against both unbound editor
        // text (`hunter2`) and bound/displayed password values (`pass`).
        for title in ["hunter2", "pass"] {
            window.title = title
            let maskedReply = agent.stateReply(for: ["op": "state", "reveal": false])
            let maskedObj = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(maskedReply.utf8)) as? [String: Any])
            XCTAssertEqual((maskedObj["window"] as? [String: Any])?["title"] as? String, "•••")
            let revealedReply = agent.stateReply(for: ["op": "state", "reveal": true])
            let revealedObj = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(revealedReply.utf8)) as? [String: Any])
            XCTAssertEqual((revealedObj["window"] as? [String: Any])?["title"] as? String, title)
        }
        window.title = "visible"
        let visibleReply = agent.stateReply(for: ["op": "state", "reveal": false])
        let visibleObj = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(visibleReply.utf8)) as? [String: Any])
        XCTAssertEqual((visibleObj["window"] as? [String: Any])?["title"] as? String, "visible")

        defer { presenter.alerts.reset() }
        presenter.press(try node("open").id)
        _ = try XCTUnwrap(presenter.alerts.presented)
        let prompt = try node("prompt-field")
        let typed = agent.type(["id": Int(prompt.id), "text": "prompt-secret"])
        XCTAssertEqual(typed["value"] as? String, "•••")
        XCTAssertEqual(prompt.editorText, "prompt-secret")
        #endif
    }
}
