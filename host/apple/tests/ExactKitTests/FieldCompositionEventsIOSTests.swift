#if os(iOS)
import UIKit
import XCTest
@testable import ExactKit

/// `compositionstart=` and `compositionend=` on iOS/tvOS plain text `input` and
/// plain `textarea` (#2787): ordering against `beforeinput`/`input`/`key`/`change`/`blur`,
/// cancellation, back-to-back sessions, controlled value rewrites held until after
/// `compositionend`, start-handler focus/disable/readonly termination, removal mid-session,
/// and one-sided/excluded fields.
@MainActor
final class FieldCompositionEventsIOSTests: XCTestCase {
    private var window: UIWindow?

    override func tearDown() {
        window?.endEditing(true)
        window?.isHidden = true
        window = nil
        super.tearDown()
    }

    private final class Log {
        var events: [String] = []
    }

    private struct Fixture {
        let presenter: Presenter
        let node: NodeView
        let other: NodeView
        let input: UITextInput & UIResponder
        let log: Log
        let changed: () -> Void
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
        window?.endEditing(true)
        window?.isHidden = true
        let win = UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 300))
        self.window = win
        let p = Presenter()
        p.viewport.frame = win.bounds
        win.addSubview(p.viewport)
        win.makeKeyAndVisible()
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": kind, "props": props, "handlers": handlers],
            ["op": "create", "id": 3, "kind": "input", "props": ["value": ""], "handlers": ["focus"]],
            ["op": "children", "id": 1, "ids": [2, 3]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 300.0],
            ["op": "frame", "id": 2, "x": 10.0, "y": 10.0, "w": 240.0, "h": 60.0],
            ["op": "frame", "id": 3, "x": 10.0, "y": 100.0, "w": 240.0, "h": 44.0],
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
        let input: UITextInput & UIResponder = try XCTUnwrap(node.field ?? node.textArea)
        XCTAssertTrue(input.becomeFirstResponder())
        input.selectedTextRange = input.textRange(from: input.endOfDocument, to: input.endOfDocument)
        let changed = { [unowned node] in if node.field != nil { node.fieldChanged() } }
        return Fixture(presenter: p, node: node, other: other, input: input, log: log, changed: changed)
    }

    private func mark(_ f: Fixture, _ text: String) {
        f.input.setMarkedText(text, selectedRange: NSRange(location: (text as NSString).length, length: 0))
        f.changed()
    }

    private func choose(_ f: Fixture, _ text: String) {
        f.input.insertText(text)
        f.changed()
    }

    private func commit(_ f: Fixture) {
        f.input.unmarkText()
        f.changed()
    }

    private func cancel(_ f: Fixture) {
        f.input.setMarkedText("", selectedRange: NSRange(location: 0, length: 0))
        f.changed()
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
            cancel(f)
            XCTAssertEqual(f.log.events, [], name)

            // Start -> update -> commit with replacement.
            mark(f, "に")
            mark(f, "にほん")
            choose(f, "日本")
            XCTAssertNil(f.input.markedTextRange, name)
            XCTAssertEqual(f.log.events, [
                "start:ab",
                "before:insertCompositionText:true", "in:abに:true",
                "before:insertCompositionText:true", "in:abにほん:true",
                "before:insertCompositionText:true", "in:ab日本:true",
                "end:ab日本",
            ], name)

            // Commit as it stands (`unmarkText`): no duplicate `input`, one `compositionend`.
            f.log.events.removeAll()
            mark(f, "ご")
            commit(f)
            XCTAssertNil(f.input.markedTextRange, name)
            XCTAssertEqual(f.log.events, [
                "start:ab日本",
                "before:insertCompositionText:true", "in:ab日本ご:true",
                "end:ab日本ご",
            ], name)

            // Cancel (`setMarkedText("")`): restoring `input` precedes `compositionend`.
            f.log.events.removeAll()
            mark(f, "x")
            cancel(f)
            XCTAssertNil(f.input.markedTextRange, name)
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
            mark(f, "に")
            choose(f, "日")
            mark(f, "本")
            commit(f)
            // Ordinary edit, key, and blur strictly follow `compositionend`.
            choose(f, "!")
            _ = f.presenter.keyDown(at: f.node, "a", code: "KeyA")
            XCTAssertTrue(try XCTUnwrap(f.other.field).becomeFirstResponder())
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
            mark(f2, "か")
            XCTAssertTrue(try XCTUnwrap(f2.other.field).becomeFirstResponder())
            XCTAssertEqual(f2.log.events, [
                "start:seed", "in:seedか:true", "end:seedか", "change:seedか", "blur",
            ], kind)

            // ⌘-chord while composing commits and delivers `compositionend` before `key`.
            let f3 = try makeFixture(kind, props: ["value": "seed"])
            mark(f3, "한")
            XCTAssertTrue(f3.node.passesComposition("Enter", command: true, down: true), kind)
            _ = f3.presenter.keyDown(at: f3.node, "Enter", held: "Meta+", code: "Enter")
            XCTAssertEqual(f3.log.events, [
                "start:seed", "in:seed한:true", "end:seed한", "key:Meta+Enter",
            ], kind)
        }
    }

    func testCompositionStartHandlerMovingFocusDisablingOrMakingReadOnly() throws {
        for kind in ["input", "textarea"] {
            // Focus move during `compositionstart`: ends immediately before `blur`, drops edit.
            let moved = try makeFixture(kind, props: ["value": "seed"], onStart: { _, other, _ in
                _ = other.field?.becomeFirstResponder()
            })
            mark(moved, "に")
            XCTAssertEqual(moved.log.events, ["start:seed", "end:seed", "blur"], kind)
            XCTAssertEqual(moved.node.fieldText, "seed", kind)
            XCTAssertTrue(moved.other.field?.isFirstResponder == true, kind)

            // Disabling during `compositionstart`: `compositionend` precedes `blur`, drops edit.
            let locked = try makeFixture(kind, props: ["value": "seed"], onStart: { node, _, _ in
                node.applyProps(set: ["disabled": "true"], clear: [])
            })
            mark(locked, "に")
            XCTAssertNil(locked.input.markedTextRange, kind)
            XCTAssertEqual(locked.log.events, ["start:seed", "end:seed", "blur"], kind)
            XCTAssertEqual(locked.node.fieldText, "seed", kind)

            // Making read-only during `compositionstart`: ends immediately without blur, drops edit.
            let ro = try makeFixture(kind, props: ["value": "seed"], onStart: { node, _, _ in
                node.applyProps(set: ["editable": "false"], clear: [])
            })
            mark(ro, "に")
            XCTAssertNil(ro.input.markedTextRange, kind)
            XCTAssertEqual(ro.log.events.prefix(2), ["start:seed", "end:seed"], kind)
            XCTAssertFalse(ro.log.events.contains { $0.hasPrefix("in:") }, kind)
            XCTAssertEqual(ro.node.fieldText, "seed", kind)
        }
    }

    func testRemovalMidCompositionDeliversNoCompositionEnd() throws {
        for kind in ["input", "textarea"] {
            let f = try makeFixture(kind, props: ["value": "seed"])
            mark(f, "に")
            XCTAssertEqual(f.log.events, ["start:seed", "in:seedに:true"], kind)

            f.presenter.apply(wireBatch([["op": "destroy", "id": 2]]))
            f.input.unmarkText()
            _ = f.other.field?.becomeFirstResponder()
            XCTAssertEqual(f.log.events, ["start:seed", "in:seedに:true"], "\(kind): removed field hears no compositionend or blur")
        }
    }

    func testControlledRewriteHeldUntilAfterCompositionEnd() throws {
        for kind in ["input", "textarea"] {
            // Candidate commit: `compositionend` sees pre-rewrite "ab日本", then "AB日本" lands.
            let f = try makeFixture(kind, props: ["value": "ab"], echo: { $0.uppercased() })
            mark(f, "に")
            mark(f, "にほん")
            XCTAssertEqual(f.node.pendingValue, "ABにほん", kind)
            choose(f, "日本")
            XCTAssertEqual(f.log.events, [
                "start:ab", "in:abに:true", "in:abにほん:true", "in:ab日本:true", "end:ab日本",
            ], kind)
            XCTAssertEqual(f.node.fieldText, "AB日本", kind)
            XCTAssertNil(f.node.pendingValue, kind)

            // Unmark commit: `compositionend` sees "abにほん", then held "ABにほん" lands.
            let f2 = try makeFixture(kind, props: ["value": "ab"], echo: { $0.uppercased() })
            mark(f2, "にほん")
            commit(f2)
            XCTAssertEqual(f2.log.events, ["start:ab", "in:abにほん:true", "end:abにほん"], kind)
            XCTAssertEqual(f2.node.fieldText, "ABにほん", kind)
            XCTAssertNil(f2.node.pendingValue, kind)

            // Cancel: `compositionend` sees "ab", then held "AB" lands.
            let f3 = try makeFixture(kind, props: ["value": "ab"], echo: { $0.uppercased() })
            mark(f3, "に")
            cancel(f3)
            XCTAssertEqual(f3.log.events, ["start:ab", "in:abに:true", "in:ab:true", "end:ab"], kind)
            XCTAssertEqual(f3.node.fieldText, "AB", kind)
            XCTAssertNil(f3.node.pendingValue, kind)

            // Blur while composing with held rewrite: `compositionend` gets "abにほん",
            // held "ABにほん" lands, then `change` carries "ABにほん", then `blur`.
            let f4 = try makeFixture(kind, props: ["value": "ab"], echo: { $0.uppercased() })
            mark(f4, "にほん")
            XCTAssertTrue(try XCTUnwrap(f4.other.field).becomeFirstResponder())
            XCTAssertEqual(f4.log.events, [
                "start:ab", "in:abにほん:true", "end:abにほん", "change:ABにほん", "blur",
            ], kind)
            XCTAssertEqual(f4.node.fieldText, "ABにほん", kind)

            // Value written directly by `compositionend` applies immediately and supersedes older held value.
            let f5 = try makeFixture(kind, props: ["value": "ab"], echo: { $0.uppercased() }, onEnd: { node, _, _ in
                node.applyProps(set: ["value": "cleared"], clear: [])
            })
            mark(f5, "にほん")
            commit(f5)
            XCTAssertEqual(f5.log.events, ["start:ab", "in:abにほん:true", "end:abにほん"], kind)
            XCTAssertEqual(f5.node.fieldText, "cleared", kind)
            XCTAssertNil(f5.node.pendingValue, kind)
        }
    }

    func testOneSidedAndExcludedFields() throws {
        // Only `compositionstart` bound: fires start, no end, cleans up session.
        let startOnly = try makeFixture("input", props: ["value": ""], handlers: ["input", "compositionstart"])
        mark(startOnly, "に")
        commit(startOnly)
        XCTAssertEqual(startOnly.log.events, ["start:", "in:に:true"])
        XCTAssertTrue(startOnly.presenter.fieldSelections.compositionSessions.isEmpty)

        // Only `compositionend` bound: no start, fires end once.
        let endOnly = try makeFixture("input", props: ["value": ""], handlers: ["input", "compositionend"])
        mark(endOnly, "に")
        commit(endOnly)
        XCTAssertEqual(endOnly.log.events, ["in:に:true", "end:に"])
        XCTAssertTrue(endOnly.presenter.fieldSelections.compositionSessions.isEmpty)

        // Neither bound: zero session tracking.
        let plain = try makeFixture("input", props: ["value": ""], handlers: ["input"])
        mark(plain, "に")
        XCTAssertTrue(plain.presenter.fieldSelections.compositionSessions.isEmpty)
        commit(plain)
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
}
#endif
