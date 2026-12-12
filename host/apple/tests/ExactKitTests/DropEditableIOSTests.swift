// @ref LLP 1094.002 D2 — an iOS input or textarea with `editable=false` yields drags
// to an accepting ancestor across hit resolution, VoiceOver drop points and parked
// `UITextDropInteraction`, and regains native text drops when flipped back to editable.
#if os(iOS)
import UIKit
import UniformTypeIdentifiers
import XCTest
@testable import ExactDragIn
@testable import ExactKit

final class DropEditableIOSTests: XCTestCase {
    private var windows: [UIWindow] = []
    private let quiet = QuietDropDelegate()
    private lazy var interaction = UIDropInteraction(delegate: quiet)

    override func tearDown() {
        for win in windows { win.isHidden = true }
        windows = []
        super.tearDown()
    }

    private func makePresenter(_ ops: [[String: Any]]) -> (Presenter, UIWindow) {
        let p = Presenter()
        let win = UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 800))
        win.makeKeyAndVisible()
        windows.append(win)
        p.viewport.frame = win.bounds
        win.addSubview(p.viewport)
        p.onDrop = { [unowned p] id, line in p.onClipboard?(id, 38, line); return true }
        p.apply(wireBatch(ops))
        win.layoutIfNeeded()
        return (p, win)
    }

    private func center(_ view: UIView) -> CGPoint {
        view.convert(CGPoint(x: view.bounds.midX, y: view.bounds.midY), to: nil)
    }

    private func plainTextProvider(_ text: String) -> NSItemProvider {
        let provider = NSItemProvider()
        provider.registerDataRepresentation(forTypeIdentifier: UTType.plainText.identifier, visibility: .all) { done in
            done(Data(text.utf8), nil)
            return nil
        }
        return provider
    }

    func testNonEditableInputAndTextAreaYieldPlainTextDragToAcceptingAncestorAndRestoreOnFlip() throws {
        ExactDragIn.install()
        for kind in ["input", "textarea"] {
            let (p, _) = makePresenter([
                ["op": "create", "id": 1, "kind": "view", "style": [:],
                 "props": ["dropAccept": "text/plain", "accessibilityLabel": "Text Zone"],
                 "handlers": ["drop", "dragenter", "dragleave"]],
                ["op": "create", "id": 2, "kind": kind, "style": [:],
                 "props": ["value": "locked", "editable": "false"], "handlers": []],
                ["op": "children", "id": 1, "ids": [2]],
                ["op": "roots", "ids": [1]],
                ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 320.0, "h": 140.0],
                ["op": "frame", "id": 2, "x": 20.0, "y": 20.0, "w": 260.0, "h": 60.0],
            ])
            let zone = try XCTUnwrap(p.views[1])
            let fieldNode = try XCTUnwrap(p.views[2])
            let field: UIView & UITextDroppable = try XCTUnwrap(kind == "input" ? fieldNode.field as (UIView & UITextDroppable)? : fieldNode.textArea)
            let drag = try XCTUnwrap(p.dragIn as? DropTarget)
            let drops = try XCTUnwrap(drag.drops)

            var events: [(UInt32, UInt32, String)] = []
            p.onClipboard = { id, ev, text in events.append((id, ev, text)) }

            // 1. With `editable="false"` (enabled single-line UITextField included):
            //    the field's text-drop interaction is parked, VoiceOver exposes the ancestor's drop point,
            //    WindowDrops proposes `.copy` and delivers plain text to the ancestor.
            if kind == "input" {
                XCTAssertTrue(try XCTUnwrap(fieldNode.field).isEnabled, "editable=false leaves UITextField enabled")
            }
            XCTAssertNil(field.textDropInteraction, "\(kind): non-editable field parks UIKit's textDropInteraction")

            let preVO = field.accessibilityDropPointDescriptors
            XCTAssertEqual(preVO?.count, 1, "\(kind): VoiceOver offers ancestor drop point while editable=false")
            XCTAssertTrue(preVO?.first?.view === zone, "\(kind): VoiceOver drop point targets accepting ancestor")

            let dropSession = MockDropSession([plainTextProvider("hello")], at: center(field))
            XCTAssertTrue(drops.dropInteraction(interaction, canHandle: dropSession))
            let proposal = drops.dropInteraction(interaction, sessionDidUpdate: dropSession)
            XCTAssertEqual(proposal.operation, .copy, "\(kind): plain-text drag over editable=false proposes .copy for ancestor")
            XCTAssertTrue(events.contains { $0.0 == 1 && $0.1 == 55 }, "\(kind): accepting ancestor hears dragenter")

            let activeVO = field.accessibilityDropPointDescriptors
            XCTAssertTrue(activeVO?.first?.view === zone, "\(kind): active drag VoiceOver drop point targets ancestor")

            let delivered = expectation(description: "\(kind) drop delivered")
            p.onClipboard = { id, ev, text in
                events.append((id, ev, text))
                if id == 1 && ev == 38 { delivered.fulfill() }
            }
            drops.dropInteraction(interaction, performDrop: dropSession)
            wait(for: [delivered], timeout: 2.0)
            drops.dropInteraction(interaction, sessionDidEnd: dropSession)
            let dropPayload = try XCTUnwrap(events.first { $0.0 == 1 && $0.1 == 38 }?.2)
            XCTAssertTrue(dropPayload.contains("\"hello\""), "\(kind): ancestor received dropped plain text: \(dropPayload)")

            // Agent drop over the non-editable field also lands on the accepting ancestor.
            events.removeAll()
            p.onClipboard = { id, ev, text in events.append((id, ev, text)) }
            let agentReadonly = drag.agentDrag(["drop": [] as [String], "text": "via-agent"], over: fieldNode)
            XCTAssertNil(agentReadonly["error"], "\(kind): agent drop over editable=false succeeds: \(agentReadonly)")
            XCTAssertEqual(agentReadonly["tapped"] as? Int, 1)

            // 2. Flip back to editable (`clear: ["editable"]`): textDropInteraction is restored,
            //    WindowDrops yields `.cancel`, the field's text-drop delegate proposes UIKit's native
            //    insertion, and VoiceOver yields to the native field.
            p.apply(wireBatch([
                ["op": "props", "id": 2, "clear": ["editable"]],
            ]))
            XCTAssertNotNil(field.textDropInteraction, "\(kind): flipping back to editable restores UIKit's textDropInteraction")
            XCTAssertNil(field.accessibilityDropPointDescriptors, "\(kind): editable field restores native VoiceOver drop points")

            let editableSession = MockDropSession([plainTextProvider("native")], at: center(field))
            let editableProposal = drops.dropInteraction(interaction, sessionDidUpdate: editableSession)
            XCTAssertEqual(editableProposal.operation, .cancel, "\(kind): editable field reclaims plain-text drag from text/plain ancestor")
            drops.dropInteraction(interaction, sessionDidEnd: editableSession)

            let fieldProp = drag.textDroppableView(field, proposalForDrop: MockTextDropRequest(editableSession))
            XCTAssertEqual(fieldProp.dropPerformer, .view, "\(kind): restored field keeps UIKit's .view performer for plain text")
            drag.textDroppableView(field, dropSessionDidEnd: editableSession)

            let agentEditable = drag.agentDrag(["drop": [] as [String], "text": "native"], over: fieldNode)
            XCTAssertNotNil(agentEditable["error"], "\(kind): agent drop over restored editable field hands off to field: \(agentEditable)")
            XCTAssertNil(agentEditable["refused"], "\(kind): field handoff is not a refusal: \(agentEditable)")
        }
    }

    func testRemovingLastDropListenerRestoresParkedFieldTextDropInteraction() throws {
        ExactDragIn.install()
        let (p, _) = makePresenter([
            ["op": "create", "id": 1, "kind": "view", "style": [:],
             "props": ["dropAccept": "text/plain"], "handlers": ["drop"]],
            ["op": "create", "id": 2, "kind": "input", "style": [:],
             "props": ["value": "locked", "editable": "false"], "handlers": []],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 300.0, "h": 120.0],
            ["op": "frame", "id": 2, "x": 10.0, "y": 10.0, "w": 240.0, "h": 44.0],
        ])
        let field = try XCTUnwrap(p.views[2]?.field)
        XCTAssertNil(field.textDropInteraction, "editable=false parks textDropInteraction while a drop listener exists")

        // Remove the drop container (so `listens` becomes false) while re-enabling editing in the same batch.
        p.apply(wireBatch([
            ["op": "create", "id": 3, "kind": "view", "style": [:], "props": [:], "handlers": []],
            ["op": "children", "id": 3, "ids": [2]],
            ["op": "roots", "ids": [3]],
            ["op": "destroy", "id": 1],
            ["op": "props", "id": 2, "clear": ["editable"]],
        ]))
        XCTAssertNotNil(field.textDropInteraction, "removing the last drop listener restores any parked textDropInteraction")
    }
}
#endif
