#if os(iOS)
import ObjectiveC
import UIKit
import XCTest
@testable import ExactKit

/// A box that gains or loses a view holding its children (a clip box, a scroller, a glass group, a glass material) moves
/// them into the view its `container` names, and names it before they move.
final class ContainerSwapIOSTests: XCTestCase {
    func testChildrenMoveIntoTheContainerTheBoxAlreadyNames() throws {
        let p = Presenter()
        defer { p.reset() }
        p.viewport.frame = CGRect(x: 0, y: 0, width: 400, height: 400)
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "view", "handlers": ["press"]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 120.0, "h": 120.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 60.0, "h": 60.0],
        ]))
        let parent = try XCTUnwrap(p.views[1]), child = try XCTUnwrap(p.views[2])
        func apply(_ step: String, style: [String: Any]? = nil, set: [String: String] = [:], clear: [String] = []) {
            if let style { p.apply(wireBatch([["op": "style", "id": 1, "style": style]])) }
            else { p.apply(wireBatch([["op": "props", "id": 1, "set": set, "clear": clear]])) }
            XCTAssertTrue(parent.container === child.superview, "\(step): the child is in the view the parent's container names")
        }
        var moves: [Bool] = []
        try watchMoves(of: child, record: { moves.append(parent.container === child.superview) }) {
            let clipped: [String: Any] = ["overflow_x": "hidden", "overflow_y": "hidden", "border_radius": 8.0,
                                          "box_shadow": [["o": [0.0, 2.0], "b": 4.0, "s": 0, "c": [0, 0, 0, 40]]]]
            var clippedScrolling = clipped
            clippedScrolling["overflow_y"] = "scroll"
            let scrolling: [String: Any] = ["overflow_y": "scroll"]
            apply("clipped", style: clipped)
            XCTAssertNotNil(parent.clipBox)
            apply("scrolling", style: clippedScrolling)
            XCTAssertNotNil(parent.scroll)
            apply("clipped again", style: clipped)
            XCTAssertNil(parent.scroll)
            apply("plain", style: [:])
            XCTAssertNil(parent.clipBox)
            if #available(iOS 26.0, *) {
                // A glass material holds the children in its content view, and a glass group in its own
                apply("glass", set: ["backgroundMaterial": "glass"])
                XCTAssertNotNil(parent.materialView)
                apply("glass, scrolling", style: scrolling)
                XCTAssertNotNil(parent.scroll)
                apply("glass, no longer scrolling", style: [:])
                apply("no glass", clear: ["backgroundMaterial"])
                apply("glass group", set: ["glassGroup": "8"])
                XCTAssertNotNil(parent.glassGroupView)
                apply("glass group, scrolling", style: scrolling)
                apply("glass group, no longer scrolling", style: [:])
                apply("no glass group", clear: ["glassGroup"])
                XCTAssertNil(parent.glassGroupView)
            }
        }
        XCTAssertFalse(moves.contains(false), "as each move lands, the parent's container is where the child is: \(moves)")
    }

    /// Runs `body` while `record` runs inside each of `node`'s `didMoveToSuperview()`, after the node's own.
    private func watchMoves(of node: NodeView, record: @escaping () -> Void, _ body: () throws -> Void) throws {
        let selector = #selector(UIView.didMoveToSuperview)
        let method = try XCTUnwrap(class_getInstanceMethod(NodeView.self, selector))
        let original = method_getImplementation(method)
        typealias Moved = @convention(c) (AnyObject, Selector) -> Void
        let call = unsafeBitCast(original, to: Moved.self)
        let replacement: @convention(block) (AnyObject) -> Void = { view in
            call(view, selector)
            if view === node { record() }
        }
        method_setImplementation(method, imp_implementationWithBlock(replacement))
        defer { method_setImplementation(method, original) }
        try body()
    }
}
#endif
