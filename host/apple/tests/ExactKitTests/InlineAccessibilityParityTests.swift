#if os(iOS)
import UIKit
import XCTest
import ExactMarkdown
@testable import ExactKit

final class InlineAccessibilityParityIOSTests: XCTestCase {
    func testHeadingAndInteractiveRunsKeepTheirAccessibilityElements() throws {
        try withPresenter { p in
            func run(_ id: Int, _ props: [String: String], handlers: [String] = []) -> [String: Any] {
                ["id": id, "parent": 1, "paint": true, "props": props, "handlers": handlers, "style": ["font_size": 18.0]]
            }
            p.apply(wireBatch([
                ["op": "language", "lang": "fr", "dir": "ltr"],
                ["op": "create", "id": 1, "kind": "text", "props": [
                    "accessibilityRole": "heading", "accessibilityLabel": "Guide", "accessibilityActions": "refresh"
                ], "style": ["font_size": 18.0]],
                ["op": "create", "id": 2, "kind": "button", "handlers": ["press"],
                 "props": ["id": "refresh", "accessibilityLabel": "Actualiser le guide"]],
                ["op": "create", "id": 3, "kind": "button", "handlers": ["press"],
                 "props": ["id": "reset", "accessibilityLabel": "Réinitialiser les options"]],
                ["op": "roots", "ids": [1, 2, 3]],
                ["op": "frame", "id": 1, "x": 16, "y": 16, "w": 360, "h": 32],
                ["op": "frame", "id": 2, "x": 16, "y": 64, "w": 160, "h": 32],
                ["op": "frame", "id": 3, "x": 16, "y": 112, "w": 160, "h": 32],
                ["op": "paragraph", "id": 1, "runs": [
                    run(11, ["text": "Lire "]),
                    run(12, ["text": "Options", "accessibilityRole": "button", "accessibilityActions": "reset"], handlers: ["press"]),
                    run(13, ["text": " ou "]),
                    run(14, ["text": "Aide", "href": "/help"]),
                ]],
            ]))
            let paragraph = try XCTUnwrap(p.views[1])
            XCTAssertFalse(paragraph.isAccessibilityElement, "UIKit must visit the heading and its inline stops")
            let first = try XCTUnwrap(paragraph.accessibilityElements as? [UIAccessibilityElement])
            let next = try XCTUnwrap(paragraph.accessibilityElements as? [UIAccessibilityElement])
            for elements in [first, next] {
                XCTAssertEqual(elements.map(\.accessibilityLabel), ["Guide", "Options", "Aide"])
                XCTAssertEqual(elements.map(\.accessibilityTraits), [[.staticText, .header], .button, .link])
                XCTAssertEqual(elements.map(\.accessibilityLanguage), ["fr", "fr", "fr"])
                XCTAssertEqual(elements.first?.accessibilityValue, "Lire Options ou Aide")
                XCTAssertEqual(elements.map { ($0 as? InspectionOwned)?.inspectionViewId }, [1, 12, 14])
                XCTAssertEqual(elements.map { $0.accessibilityCustomActions?.map(\.name) ?? [] },
                               [["Actualiser le guide"], ["Réinitialiser les options"], []])
            }
            for (original, repeated) in zip(first, next) {
                XCTAssertTrue(original === repeated, "repeated UIKit queries keep the \(original.accessibilityLabel ?? "unnamed") stop")
            }
        }
    }

    func testReaderAtomRemainsAfterTheParagraphSummary() throws {
        ExactMarkdown.install()
        try withPresenter { p in
            p.apply(wireBatch([
                ["op": "create", "id": 1, "kind": "text", "handlers": ["atompress"], "props": [
                    "text": "Assigned to [Ada](act:ada)", "markup": "markdown",
                    "atoms": #"[{"name":"act","link":"act:","role":"button"}]"#,
                    "atomFaces": #"[{"source":"[Ada](act:ada)","label":"Ada"}]"#,
                ], "style": ["font_size": 16.0]],
                ["op": "roots", "ids": [1]],
                ["op": "frame", "id": 1, "x": 16, "y": 16, "w": 360, "h": 32],
            ]))
            let paragraph = try XCTUnwrap(p.views[1])
            XCTAssertFalse(paragraph.isAccessibilityElement)
            for _ in 0..<2 {
                let elements = try XCTUnwrap(paragraph.accessibilityElements as? [UIAccessibilityElement])
                XCTAssertEqual(elements.map(\.accessibilityLabel), ["Assigned to Ada", "Ada"])
                XCTAssertEqual(elements.map(\.accessibilityTraits), [.staticText, .button])
            }
        }
    }

    private func withPresenter(_ check: (Presenter) throws -> Void) rethrows {
        let session = ExactApp.shared.makeSession(label: "inline-accessibility-parity")
        defer { session.destroy() }
        let p = session.presenter
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 200))
        p.viewport.frame = window.bounds
        window.addSubview(p.viewport)
        window.makeKeyAndVisible()
        defer { window.isHidden = true }
        try check(p)
    }
}
#endif
