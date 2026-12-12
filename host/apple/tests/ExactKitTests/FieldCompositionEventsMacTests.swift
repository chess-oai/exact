#if os(macOS)
import AppKit
import XCTest
@testable import ExactKit

/// `compositionstart=` and `compositionend=` on macOS plain text `input` and
/// plain `textarea` (#2787): ordering against `beforeinput`/`input`/`key`/`change`/`blur`,
/// cancellation, back-to-back sessions, controlled value rewrites held until after
/// `compositionend`, start-handler focus/disable/readonly termination, removal mid-session,
/// and one-sided/excluded fields.
@MainActor
final class FieldCompositionEventsMacTests: XCTestCase {
    private var window: NSWindow!
    private var presenters: [Presenter] = []
    private let none = NSRange(location: NSNotFound, length: 0)

    override func tearDown() {
        close()
        presenters = []
        super.tearDown()
    }

    private func close() {
        window?.makeFirstResponder(nil)
        window?.close()
        window = nil
    }

    private final class Log {
        var events: [String] = []
    }

    private struct Fixture {
        let presenter: Presenter
        let node: NodeView
        let other: NodeView
        let editor: NSTextView
        let log: Log
    }

    private func makeFixture(
        _ kind: String,
        props: [String: String] = ["value": "ab"],
        handlers: [String] = ["beforeinput", "input", "change", "key", "blur", "compositionstart", "compositionend"],
        echo: ((String) -> String)? = { $0 },
        onStart: ((NodeView, NodeView, String) -> Void)? = nil,
        onEnd: ((NodeView, NodeView, String) -> Void)? = nil,
        recordBeforeInput: Bool = false
    ) throws -> Fixture {
        _ = NSApplication.shared
        close()
        let p = Presenter()
        presenters.append(p)
        window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 320, height: 220),
                          styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = p.viewport
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": kind, "props": props, "handlers": handlers],
            ["op": "create", "id": 3, "kind": "input", "props": ["value": ""], "handlers": ["focus"]],
            ["op": "children", "id": 1, "ids": [2, 3]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 320, "h": 220],
            ["op": "frame", "id": 2, "x": 10, "y": 10, "w": 220, "h": 60],
            ["op": "frame", "id": 3, "x": 10, "y": 90, "w": 220, "h": 30],
        ]))
        let node = try XCTUnwrap(p.views[2])
        let other = try XCTUnwrap(p.views[3])
        let log = Log()
        p.fieldSelections.onBeforeInput = { _, _, _, edit in
            if recordBeforeInput { log.events.append("before:\(edit.inputType):\(edit.isComposing)") }
        }
        p.onInput = { [unowned node] _, value in
            let composing = p.fieldSelections.input(node.id)?.isComposing ?? false
            log.events.append("in:\(value):\(composing)")
            if let echo { node.applyProps(set: ["value": echo(value)], clear: []) }
        }
        p.onChange = { _, value in log.events.append("change:\(value)") }
        p.onBlur = { id in if id == node.id { log.events.append("blur") } }
        p.onKey = { id, press in if id == node.id && !press.up { log.events.append("key:\(press.chord)") } }
        p.fieldSelections.onCompositionStart = { [unowned node, unowned other] id, value in
            if id == node.id {
                log.events.append("start:\(value)")
                onStart?(node, other, value)
            }
        }
        p.fieldSelections.onCompositionEnd = { [unowned node, unowned other] id, value in
            if id == node.id {
                log.events.append("end:\(value)")
                onEnd?(node, other, value)
            }
        }
        XCTAssertTrue(window.makeFirstResponder(try XCTUnwrap(node.field ?? node.textArea)))
        let editor = try XCTUnwrap(window.firstResponder as? NSTextView)
        editor.setSelectedRange(NSRange(location: (editor.string as NSString).length, length: 0))
        return Fixture(presenter: p, node: node, other: other, editor: editor, log: log)
    }

    private func mark(_ editor: NSTextView, _ text: String) {
        editor.setMarkedText(text, selectedRange: NSRange(location: (text as NSString).length, length: 0), replacementRange: none)
    }

    private func cancel(_ editor: NSTextView) {
        editor.setMarkedText("", selectedRange: NSRange(location: 0, length: 0), replacementRange: none)
    }

    func testCompositionStartCommitAndCancelOrder() throws {
        for (kind, props) in [
            ("input", ["value": "ab"]),
            ("input", ["value": "ab", "type": "search"]),
            ("textarea", ["value": "ab"]),
        ] {
            let name = props["type"] ?? kind
            let f = try makeFixture(kind, props: props, recordBeforeInput: true)

            // Empty cancel when not composing fires nothing.
            cancel(f.editor)
            XCTAssertEqual(f.log.events, [], name)

            // Start -> update -> commit with replacement.
            mark(f.editor, "に")
            mark(f.editor, "にほん")
            f.editor.insertText("日本", replacementRange: none)
            XCTAssertFalse(f.editor.hasMarkedText(), name)
            XCTAssertEqual(f.log.events, [
                "start:ab",
                "before:insertCompositionText:true", "in:abに:true",
                "before:insertCompositionText:true", "in:abにほん:true",
                "before:insertCompositionText:true", "in:ab日本:true",
                "end:ab日本",
            ], name)

            // Commit as it stands (`unmarkText`): no duplicate `input`, one `compositionend`.
            f.log.events.removeAll()
            mark(f.editor, "ご")
            f.editor.unmarkText()
            XCTAssertFalse(f.editor.hasMarkedText(), name)
            XCTAssertEqual(f.log.events, [
                "start:ab日本",
                "before:insertCompositionText:true", "in:ab日本ご:true",
                "end:ab日本ご",
            ], name)

            // Cancel (`setMarkedText("")`): restoring `input` precedes `compositionend`.
            f.log.events.removeAll()
            mark(f.editor, "x")
            cancel(f.editor)
            XCTAssertFalse(f.editor.hasMarkedText(), name)
            XCTAssertEqual(f.log.events, [
                "start:ab日本ご",
                "before:insertCompositionText:true", "in:ab日本ごx:true",
                "before:insertCompositionText:true", "in:ab日本ご:true",
                "end:ab日本ご",
            ], name)
        }
    }

    func testBackToBackBlurAndOrderingBeforeLaterEvents() throws {
        for kind in ["input", "textarea"] {
            let f = try makeFixture(kind, props: ["value": ""], recordBeforeInput: true)

            // Back-to-back commit + immediate next composition start.
            mark(f.editor, "に")
            f.editor.insertText("日", replacementRange: none)
            mark(f.editor, "本")
            f.editor.unmarkText()
            // Ordinary edit, key, and blur strictly follow `compositionend`.
            f.editor.insertText("!", replacementRange: none)
            _ = f.presenter.keyDown(at: f.node, "a", code: "KeyA")
            XCTAssertTrue(window.makeFirstResponder(f.other.field))
            XCTAssertEqual(f.log.events, [
                "start:",
                "before:insertCompositionText:true", "in:に:true",
                "before:insertCompositionText:true", "in:日:true",
                "end:日",
                "start:日",
                "before:insertCompositionText:true", "in:日本:true",
                "end:日本",
                "before:insertText:false", "in:日本!:false",
                "key:a",
                "change:日本!",
                "blur",
            ], kind)

            // Focus loss while composing: `compositionend` runs before `change` and `blur`.
            let f2 = try makeFixture(kind, props: ["value": "seed"])
            mark(f2.editor, "か")
            XCTAssertTrue(window.makeFirstResponder(f2.other.field))
            XCTAssertEqual(f2.log.events, [
                "start:seed", "in:seedか:true", "end:seedか", "change:seedか", "blur",
            ], kind)

            // ⌘-chord while composing commits and delivers `compositionend` before `key`.
            let f3 = try makeFixture(kind, props: ["value": "seed"])
            mark(f3.editor, "한")
            let chord = try XCTUnwrap(NSEvent.keyEvent(
                with: .keyDown, location: .zero, modifierFlags: [.command],
                timestamp: 1, windowNumber: window.windowNumber, context: nil,
                characters: "\r", charactersIgnoringModifiers: "\r", isARepeat: false, keyCode: 36))
            XCTAssertTrue(f3.presenter.passesComposition(chord, at: f3.editor), kind)
            _ = f3.presenter.keyDown(at: f3.node, "Enter", held: "Meta+", code: "Enter")
            XCTAssertEqual(f3.log.events, [
                "start:seed", "in:seed한:true", "end:seed한", "key:Meta+Enter",
            ], kind)
        }
    }

    func testCompositionStartHandlerMovingFocusDisablingOrMakingReadOnly() throws {
        for kind in ["input", "textarea"] {
            // Focus move during `compositionstart`: ends immediately before `blur`, drops edit.
            let moved = try makeFixture(kind, props: ["value": "seed"], onStart: { [unowned self] _, other, _ in
                _ = self.window.makeFirstResponder(other.field)
            })
            mark(moved.editor, "に")
            XCTAssertEqual(moved.log.events, ["start:seed", "end:seed", "blur"], kind)
            XCTAssertEqual(moved.node.fieldText, "seed", kind)
            XCTAssertTrue(window.firstResponder === moved.other.field?.currentEditor(), kind)

            // Disabling during `compositionstart`: `compositionend` precedes `blur`, drops edit.
            let locked = try makeFixture(kind, props: ["value": "seed"], onStart: { node, _, _ in
                node.applyProps(set: ["disabled": "true"], clear: [])
            })
            mark(locked.editor, "に")
            XCTAssertFalse(locked.editor.hasMarkedText(), kind)
            XCTAssertEqual(locked.log.events.prefix(2), ["start:seed", "end:seed"], kind)
            XCTAssertFalse(locked.log.events.contains { $0.hasPrefix("in:") }, kind)
            XCTAssertEqual(locked.node.fieldText, "seed", kind)

            // Making read-only during `compositionstart`: ends immediately (and before AppKit's
            // field-editor blur on `NSTextField`), drops edit.
            let ro = try makeFixture(kind, props: ["value": "seed"], onStart: { node, _, _ in
                node.applyProps(set: ["editable": "false"], clear: [])
            })
            mark(ro.editor, "に")
            XCTAssertFalse(ro.editor.hasMarkedText(), kind)
            let expectedRo = kind == "input" ? ["start:seed", "end:seed", "blur"] : ["start:seed", "end:seed"]
            XCTAssertEqual(ro.log.events, expectedRo, kind)
            XCTAssertEqual(ro.node.fieldText, "seed", kind)
        }
    }

    func testRemovalMidCompositionDeliversNoCompositionEnd() throws {
        for kind in ["input", "textarea"] {
            let f = try makeFixture(kind, props: ["value": "seed"])
            mark(f.editor, "に")
            XCTAssertEqual(f.log.events, ["start:seed", "in:seedに:true"], kind)

            f.presenter.apply(wireBatch([["op": "destroy", "id": 2]]))
            f.editor.unmarkText()
            _ = window.makeFirstResponder(f.other.field)
            XCTAssertEqual(f.log.events, ["start:seed", "in:seedに:true"], "\(kind): removed field hears no compositionend or blur")
        }
    }

    func testControlledRewriteHeldUntilAfterCompositionEnd() throws {
        for kind in ["input", "textarea"] {
            // Candidate commit: `compositionend` sees pre-rewrite "ab日本", then "AB日本" lands.
            let f = try makeFixture(kind, props: ["value": "ab"], echo: { $0.uppercased() })
            mark(f.editor, "に")
            mark(f.editor, "にほん")
            XCTAssertEqual(f.node.pendingValue, "ABにほん", kind)
            f.editor.insertText("日本", replacementRange: none)
            XCTAssertEqual(f.log.events, [
                "start:ab", "in:abに:true", "in:abにほん:true", "in:ab日本:true", "end:ab日本",
            ], kind)
            XCTAssertEqual(f.editor.string, "AB日本", kind)
            XCTAssertNil(f.node.pendingValue, kind)

            // Unmark commit: `compositionend` sees "abにほん", then held "ABにほん" lands.
            let f2 = try makeFixture(kind, props: ["value": "ab"], echo: { $0.uppercased() })
            mark(f2.editor, "にほん")
            f2.editor.unmarkText()
            XCTAssertEqual(f2.log.events, ["start:ab", "in:abにほん:true", "end:abにほん"], kind)
            XCTAssertEqual(f2.editor.string, "ABにほん", kind)
            XCTAssertNil(f2.node.pendingValue, kind)

            // Cancel: `compositionend` sees "ab", then held "AB" lands.
            let f3 = try makeFixture(kind, props: ["value": "ab"], echo: { $0.uppercased() })
            mark(f3.editor, "に")
            cancel(f3.editor)
            XCTAssertEqual(f3.log.events, ["start:ab", "in:abに:true", "in:ab:true", "end:ab"], kind)
            XCTAssertEqual(f3.editor.string, "AB", kind)
            XCTAssertNil(f3.node.pendingValue, kind)

            // Blur while composing with held rewrite: `compositionend` gets "abにほん",
            // held "ABにほん" lands, then `change` carries "ABにほん", then `blur`.
            let f4 = try makeFixture(kind, props: ["value": "ab"], echo: { $0.uppercased() })
            mark(f4.editor, "にほん")
            XCTAssertTrue(window.makeFirstResponder(f4.other.field))
            XCTAssertEqual(f4.log.events, [
                "start:ab", "in:abにほん:true", "end:abにほん", "change:ABにほん", "blur",
            ], kind)
            XCTAssertEqual(f4.node.fieldText, "ABにほん", kind)

            // Value written directly by `compositionend` applies immediately and supersedes older held value.
            let f5 = try makeFixture(kind, props: ["value": "ab"], echo: { $0.uppercased() }, onEnd: { node, _, _ in
                node.applyProps(set: ["value": "cleared"], clear: [])
            })
            mark(f5.editor, "にほん")
            f5.editor.unmarkText()
            XCTAssertEqual(f5.log.events, ["start:ab", "in:abにほん:true", "end:abにほん"], kind)
            XCTAssertEqual(f5.editor.string, "cleared", kind)
            XCTAssertNil(f5.node.pendingValue, kind)
        }
    }

    func testOneSidedAndExcludedFields() throws {
        // Only `compositionstart` bound: fires start, no end, cleans up session.
        let startOnly = try makeFixture("input", props: ["value": ""], handlers: ["input", "compositionstart"])
        mark(startOnly.editor, "に")
        startOnly.editor.unmarkText()
        XCTAssertEqual(startOnly.log.events, ["start:", "in:に:true"])
        XCTAssertTrue(startOnly.presenter.fieldSelections.compositionSessions.isEmpty)

        // Only `compositionend` bound: no start, fires end once.
        let endOnly = try makeFixture("input", props: ["value": ""], handlers: ["input", "compositionend"])
        mark(endOnly.editor, "に")
        endOnly.editor.unmarkText()
        XCTAssertEqual(endOnly.log.events, ["in:に:true", "end:に"])
        XCTAssertTrue(endOnly.presenter.fieldSelections.compositionSessions.isEmpty)

        // Neither bound: zero session tracking.
        let plain = try makeFixture("input", props: ["value": ""], handlers: ["input"])
        mark(plain.editor, "に")
        XCTAssertTrue(plain.presenter.fieldSelections.compositionSessions.isEmpty)
        plain.editor.unmarkText()
        XCTAssertEqual(plain.log.events, ["in:に:true"])

        // Excluded fields: `type="password"` and Markdown `textarea`.
        let p = Presenter()
        let pw = NodeView(id: 10, kind: "input", presenter: p)
        pw.props = ["type": "password"]
        XCTAssertFalse(pw.supportsCompositionEvents)
        let md = NodeView(id: 11, kind: "textarea", presenter: p)
        md.props = ["markup": "markdown"]
        XCTAssertFalse(md.supportsCompositionEvents)
    }

    func testCompositionEndFlushBeforeInputAbortsWhenFieldRemovedOrDisabled() throws {
        let removed = try makeFixture("textarea", props: ["value": "seed"], onEnd: { node, _, _ in
            node.presenter?.apply(wireBatch([["op": "destroy", "id": 2]]))
        }, recordBeforeInput: true)
        XCTAssertTrue(removed.presenter.fieldSelections.beginComposition(removed.node))
        removed.editor.insertText("!", replacementRange: none)
        XCTAssertEqual(removed.log.events, ["start:seed", "end:seed"])
        XCTAssertEqual(removed.editor.string, "seed")

        let locked = try makeFixture("textarea", props: ["value": "seed"], onEnd: { node, _, _ in
            node.applyProps(set: ["disabled": "true"], clear: [])
        }, recordBeforeInput: true)
        XCTAssertTrue(locked.presenter.fieldSelections.beginComposition(locked.node))
        locked.editor.insertText("!", replacementRange: none)
        XCTAssertEqual(Array(locked.log.events.prefix(2)), ["start:seed", "end:seed"])
        XCTAssertFalse(locked.log.events.contains { $0.hasPrefix("before:") || $0.hasPrefix("in:") })
        XCTAssertEqual(locked.editor.string, "seed")
    }

    /// End-to-end compiled `.contract` plan through `ExactSession` + Rust `exact_dispatch`
    /// (ABI kinds 74 and 75), verifying `compositionstart=` / `compositionend=` delivery
    /// and held controlled-value rewrites landing after `compositionend`.
    func testContractSessionDeliversCompositionStartAndEndAndHoldsRewrite() throws {
        _ = NSApplication.shared
        close()
        let root = URL(fileURLWithPath: #filePath).deletingLastPathComponent().appendingPathComponent("../../../..").standardizedFileURL
        let stem = "target/composition-session-\(UUID().uuidString)"
        let source = root.appendingPathComponent("\(stem).contract")
        let plan = root.appendingPathComponent("\(stem).plan")
        defer {
            try? FileManager.default.removeItem(at: source)
            try? FileManager.default.removeItem(at: plan)
        }
        let contract = """
        component App
          state text = "ab"
          state log = ""
          action onInput(v: string)
            text = `R:${v}`
            log = `${log}in:${v}|`
          action onStart(v: string)
            log = `${log}start:${v}|`
          action onEnd(v: string)
            log = `${log}end:${v}|`
          view
            column
              input testId="field" value=text input=onInput compositionstart=onStart compositionend=onEnd
              text testId="log" log
        """
        try contract.write(to: source, atomically: true, encoding: .utf8)
        let compiler = Process()
        compiler.executableURL = URL(fileURLWithPath: try XCTUnwrap(ProcessInfo.processInfo.environment["EXACT_CONTRACT"]))
        compiler.arguments = ["build", source.path, "-o", plan.path]
        try compiler.run()
        compiler.waitUntilExit()
        XCTAssertEqual(compiler.terminationStatus, 0)

        let session = ExactApp.shared.makeSession(label: "composition-events")
        defer { session.destroy() }
        window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 400, height: 300),
                          styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = session.presenter.viewport
        XCTAssertNil(session.boot(plan: try Data(contentsOf: plan), size: CGSize(width: 400, height: 300)).error)

        let node = try XCTUnwrap(session.presenter.views.values.first { $0.props["testId"] == "field" })
        let logNode = try XCTUnwrap(session.presenter.views.values.first { $0.props["testId"] == "log" })
        XCTAssertTrue(window.makeFirstResponder(try XCTUnwrap(node.field)))
        let editor = try XCTUnwrap(window.firstResponder as? NSTextView)
        editor.setSelectedRange(NSRange(location: (editor.string as NSString).length, length: 0))

        mark(editor, "に")
        XCTAssertEqual(logNode.paragraphText, "start:ab|in:abに|")
        XCTAssertEqual(editor.string, "abに", "rewrite held while composing")

        editor.insertText("日", replacementRange: none)
        XCTAssertEqual(logNode.paragraphText, "start:ab|in:abに|in:ab日|end:ab日|")
        XCTAssertEqual(editor.string, "R:ab日", "held rewrite lands after compositionend")
        XCTAssertNil(node.pendingValue)
    }
}
#endif
