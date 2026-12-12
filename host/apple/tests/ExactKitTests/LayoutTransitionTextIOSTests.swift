#if os(iOS)
import UIKit
import XCTest
@testable import ExactKit

/// `tests/fixtures/narrowing-text.contract`: a box of wrapped text that an
/// action narrows under a layout transition's spring (LLP 1063).
///   bun host/apple/build.mjs --test --ios --only LayoutTransitionTextIOSTests
final class LayoutTransitionTextIOSTests: XCTestCase {
    private var window: UIWindow?
    private var session: ExactSession?

    override func tearDown() {
        session?.destroy()
        session = nil
        window?.isHidden = true
        window = nil
        super.tearDown()
    }

    /// The transition resizes the box's surface alone (`Surface.swift`): the
    /// paragraph takes its new width at once and is painted for it in the
    /// press's batch. `TextBoxLayer` is only needed here for a UIKit resize.
    func testTextInABoxNarrowedUnderALayoutTransitionIsPaintedAtItsNewWidthInThePressBatch() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "the paragraph is painted in a scene's window") }
        let session = ExactApp.shared.makeSession(label: "narrowing-text")
        self.session = session
        let view = ExactView(session: session), host = UIViewController()
        let window = UIWindow(windowScene: scene)
        window.rootViewController = host
        window.makeKeyAndVisible()
        host.view.addSubview(view)
        self.window = window
        XCTAssertNil(session.boot(plan: try fixturePlan("NARROWING_TEXT"), size: window.bounds.size).error)
        view.frame = host.view.bounds
        view.layoutIfNeeded()
        func node(_ testId: String) -> NodeView? { session.presenter.views.values.first { $0.props["testId"] == testId } }
        // A frame shows it: UIKit would animate its resize, were an animation open (`Presenter.showed`)
        waitFor("the paragraph is painted and shown") { node("words").map { $0.textRasterLayer?.presentation() != nil && $0.shown == .showed } == true }
        let box = try XCTUnwrap(node("box")), words = try XCTUnwrap(node("words"))
        let wide = try XCTUnwrap(words.textRasterKey).size
        XCTAssertEqual(wide.width, 300, accuracy: 0.5)

        session.presenter.onPress?(try XCTUnwrap(node("toggle")).id)
        XCTAssertEqual(box.bounds.width, 180, accuracy: 0.5, "the box is laid out at its new width")
        XCTAssertEqual(box.layoutResize.width, 120, accuracy: 0.5, "and its surface still shows the old one")
        let narrow = try XCTUnwrap(words.textRasterKey, "the paragraph is painted in the press's batch").size
        XCTAssertTrue(words.textRasterReady)
        XCTAssertEqual(narrow, words.paragraphBox().size, "for its new box")
        XCTAssertEqual(narrow.width, 180, accuracy: 0.5)
        XCTAssertGreaterThan(narrow.height, wide.height, "on more lines")
        XCTAssertNil(words.textBoxLayer, "the surface owns the resize")
    }

    /// Narrowing a visible fixed-height or `line-clamp` paragraph (whose height stays unchanged so
    /// the old 300-pt raster frame still contains the 180-pt visible rect) must paint urgently in
    /// the batch instead of waiting on a background worker and showing cut old lines.
    func testNarrowingAFixedHeightOrLineClampedParagraphPaintsUrgentlyWithWorkersHeld() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "the paragraph is painted in a scene's window") }
        let session = ExactApp.shared.makeSession(label: "narrow-fixed-clamped")
        self.session = session
        session.activatedGeneration = session.generation
        let p = session.presenter, host = UIViewController()
        let window = UIWindow(windowScene: scene)
        window.rootViewController = host
        window.makeKeyAndVisible()
        host.view.addSubview(p.viewport)
        p.viewport.frame = window.bounds
        self.window = window
        defer {
            RegionTextExecutor.queue.isSuspended = false
        }

        let prose = "The quick brown fox jumps over the lazy dog again and again across a long line of text."
        let ops: [[String: Any]] = [
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "text", "props": ["text": prose], "style": ["font_size": 16, "overflow_y": "hidden"]],
            ["op": "create", "id": 3, "kind": "text", "props": ["text": prose], "style": ["font_size": 16, "line_clamp": 2]],
            ["op": "children", "id": 1, "ids": [2, 3]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 390.0, "h": 400.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 300.0, "h": 40.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 60.0, "w": 300.0, "h": 40.0],
        ]
        p.apply(wireBatch(ops))
        let fixed = try XCTUnwrap(p.views[2]), clamped = try XCTUnwrap(p.views[3])
        waitFor("both paragraphs paint at 300pt") {
            fixed.textRasterReady && clamped.textRasterReady &&
            fixed.textRasterKey?.size.width == 300 && clamped.textRasterKey?.size.width == 300
        }

        // Hold all background text workers, then narrow both paragraphs keeping height 40 unchanged.
        RegionTextExecutor.queue.isSuspended = true
        p.apply(wireBatch([
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 180.0, "h": 40.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 60.0, "w": 180.0, "h": 40.0],
        ]))

        XCTAssertTrue(fixed.textRasterReady, "fixed-height narrowed paragraph must paint urgently in the batch")
        XCTAssertEqual(try XCTUnwrap(fixed.textRasterKey).size.width, 180, accuracy: 0.5)
        XCTAssertTrue(clamped.textRasterReady, "line-clamp narrowed paragraph must paint urgently in the batch")
        XCTAssertEqual(try XCTUnwrap(clamped.textRasterKey).size.width, 180, accuracy: 0.5)
    }
}
#endif
