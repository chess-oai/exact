import Foundation
import XCTest
@testable import ExactKit

// It compiles its plan with the Contract compiler through `Process`, which iOS lacks; the
// style record it tests is the Rust side's, shared by both hosts.
#if os(macOS)
import AppKit

/// CSS's logical inline sides (LLP 1001 §1) reach the presenter as layout
/// placed them: right to left, a box's inline start is its right, and the
/// row that marks the pair logical is not sent.
final class InlineSidesMacTests: XCTestCase {
    private func compile(_ source: String) throws -> Data {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }
        try source.write(to: dir.appendingPathComponent("app.contract"), atomically: true, encoding: .utf8)
        let compiler = Process()
        compiler.executableURL = URL(fileURLWithPath: try XCTUnwrap(ProcessInfo.processInfo.environment["EXACT_CONTRACT"], "build.mjs --test builds the Contract compiler and names it"))
        compiler.arguments = ["build", dir.appendingPathComponent("app.contract").path, "-o", dir.appendingPathComponent("app.plan").path]
        try compiler.run(); compiler.waitUntilExit()
        XCTAssertEqual(compiler.terminationStatus, 0)
        return try Data(contentsOf: dir.appendingPathComponent("app.plan"))
    }

    func testALogicalSideIsReadWhereLayoutPlacedIt() throws {
        _ = NSApplication.shared
        let session = ExactApp.shared.makeSession(label: "inline-sides")
        defer { session.destroy() }
        let source = """
        component Probe
          view
            column direction="rtl" width=400 testId="page"
              column padding-inline-start=8 margin-inline-end=20 testId="box"
                column height=10 testId="inner"
              button "Go" padding-inline="16 4" testId="button"
              column position="relative" width=400 height=80 testId="stage"
                view position="absolute" top=0 inset-inline-start=10 width=40 height=20 testId="abs-start"
                view position="absolute" top=20 inset-inline="10 30" height=20 testId="abs-stretch"
                view position="relative" inset-inline-start=12 width=40 height=20 testId="rel-start"

        """
        XCTAssertNil(session.boot(plan: try compile(source), size: CGSize(width: 400, height: 400)).error)
        session.presenter.settlePump()
        func node(_ testId: String) throws -> NodeView {
            try XCTUnwrap(session.presenter.views.values.first { $0.props["testId"] == testId })
        }
        let box = try node("box"), inner = try node("inner"), button = try node("button")
        let absStart = try node("abs-start"), absStretch = try node("abs-stretch"), relStart = try node("rel-start")
        XCTAssertEqual(box.number("padding_right"), 8)
        XCTAssertEqual(box.number("padding_left"), 0)
        XCTAssertNil(box.style["padding_inline_sides"])
        XCTAssertEqual(box.laidOutFrame.minX, 20)
        XCTAssertEqual(box.laidOutFrame.width, 380)
        XCTAssertEqual(inner.laidOutFrame.minX, 0)
        XCTAssertEqual(inner.laidOutFrame.width, 372)
        // A native button's face takes its start on the right too.
        XCTAssertEqual(button.number("padding_right"), 16)
        XCTAssertEqual(button.number("padding_left"), 4)
        // Logical inline inset sides place on the right under RTL and omit the marker row.
        XCTAssertNil(absStart.style["inset_inline_sides"])
        XCTAssertEqual(absStart.laidOutFrame.minX, 350)
        XCTAssertEqual(absStart.laidOutFrame.width, 40)
        XCTAssertEqual(absStretch.laidOutFrame.minX, 30)
        XCTAssertEqual(absStretch.laidOutFrame.width, 360)
        XCTAssertEqual(relStart.laidOutFrame.minX, 348)
        XCTAssertEqual(relStart.laidOutFrame.width, 40)
    }
}
#endif
