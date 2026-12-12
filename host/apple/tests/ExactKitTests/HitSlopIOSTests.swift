#if os(iOS)
import UIKit
import XCTest
@testable import ExactKit

/// `-exact-hit-slop` (Charlie, 2026-11-10): a small button takes a touch
/// past its box, its frame unmoved; a sibling painted over the slop keeps
/// its own touches; an `overflow` ancestor, or the button's own, clips it.
///   bun host/apple/build.mjs --test --ios
final class HitSlopIOSTests: XCTestCase {
    private var window: UIWindow!
    private var session: ExactSession?
    override func tearDown() { window = nil; session = nil }

    private func presenter(_ button: [String: Any], clip: Bool = false) -> Presenter {
        let session = ExactApp.shared.makeSession(label: "hit-slop-ios")
        self.session = session
        let p = session.presenter
        window = UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 400))
        p.viewport.frame = window.bounds
        window.addSubview(p.viewport)
        window.makeKeyAndVisible()
        // A screen (1) holding a box (4) that holds a 24-point button (2) and,
        // after it, a sibling (3) whose box starts 6 points past its right edge.
        let holder: [String: Any] = clip ? ["overflow_x": "hidden", "overflow_y": "hidden"] : [:]
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 4, "kind": "view", "style": holder],
            ["op": "create", "id": 2, "kind": "view", "handlers": ["press"], "props": ["testId": "small"], "style": button],
            ["op": "create", "id": 3, "kind": "view", "handlers": ["press"], "props": ["testId": "next"]],
            ["op": "children", "id": 4, "ids": [2, 3]], ["op": "children", "id": 1, "ids": [4]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 400.0],
            ["op": "frame", "id": 4, "x": 100.0, "y": 100.0, "w": 100.0, "h": 24.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 24.0, "h": 24.0],
            ["op": "frame", "id": 3, "x": 30.0, "y": 0.0, "w": 40.0, "h": 24.0],
        ]))
        window.layoutIfNeeded()
        return p
    }

    private let slop: [String: Any] = ["hit_slop_top": 10, "hit_slop_right": 10, "hit_slop_bottom": 10, "hit_slop_left": 10]

    func testASlopTakesTouchesPastTheBoxAndMovesNothing() throws {
        let p = presenter(slop)
        let button = try XCTUnwrap(p.views[2])
        XCTAssertEqual(button.frame, CGRect(x: 0, y: 0, width: 24, height: 24), "layout never sees the slop")
        XCTAssertEqual(button.bounds, CGRect(x: 0, y: 0, width: 24, height: 24))
        for point in [CGPoint(x: 95, y: 112), CGPoint(x: 112, y: 92), CGPoint(x: 112, y: 132), CGPoint(x: 127, y: 112)] {
            XCTAssertTrue(window.hitTest(point, with: nil) === button, "in the slop: \(point)")
        }
        XCTAssertTrue(window.hitTest(CGPoint(x: 112, y: 112), with: nil) === button, "its box")
        XCTAssertFalse(window.hitTest(CGPoint(x: 88, y: 112), with: nil) === button, "past the slop")
        // The sibling paints over the slop where their boxes meet.
        XCTAssertTrue(window.hitTest(CGPoint(x: 132, y: 112), with: nil) === p.views[3])
        let plain = presenter([:])
        XCTAssertFalse(window.hitTest(CGPoint(x: 95, y: 112), with: nil) === plain.views[2], "no slop, no touch")
    }

    func testAClipCutsTheSlop() throws {
        let clipped = presenter(slop, clip: true)
        XCTAssertFalse(window.hitTest(CGPoint(x: 95, y: 112), with: nil) === clipped.views[2], "outside the clipping parent")
        XCTAssertTrue(window.hitTest(CGPoint(x: 127, y: 112), with: nil) === clipped.views[2], "inside it")
        var own = slop
        own["overflow_x"] = "hidden"; own["overflow_y"] = "hidden"
        let p = presenter(own)
        XCTAssertFalse(window.hitTest(CGPoint(x: 95, y: 112), with: nil) === p.views[2], "its own overflow clips its slop")
    }

    private func paragraphPresenter(
        runs: [[String: Any]],
        paraStyle: [String: Any] = [:],
        holderStyle: [String: Any] = [:],
        frame: CGRect = CGRect(x: 0, y: 0, width: 120, height: 100),
        holderFrame: CGRect = CGRect(x: 100, y: 100, width: 120, height: 100)
    ) -> (Presenter, NodeView) {
        let session = ExactApp.shared.makeSession(label: "hit-slop-ios")
        self.session = session
        let p = session.presenter
        window = UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 400))
        p.viewport.frame = window.bounds
        window.addSubview(p.viewport)
        window.makeKeyAndVisible()
        var style: [String: Any] = ["font_size": 20.0, "line_height": 2.0, "white_space": "pre"]
        for (k, v) in paraStyle { style[k] = v }
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 4, "kind": "view", "style": holderStyle],
            ["op": "create", "id": 2, "kind": "text", "style": style],
            ["op": "children", "id": 4, "ids": [2]],
            ["op": "children", "id": 1, "ids": [4]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 400.0],
            ["op": "frame", "id": 4, "x": Double(holderFrame.minX), "y": Double(holderFrame.minY),
             "w": Double(holderFrame.width), "h": Double(holderFrame.height)],
            ["op": "frame", "id": 2, "x": Double(frame.minX), "y": Double(frame.minY),
             "w": Double(frame.width), "h": Double(frame.height)],
            ["op": "paragraph", "id": 2, "runs": runs],
        ]))
        window.layoutIfNeeded()
        return (p, p.views[2]!)
    }

    func testInlineHitSlopClosesInterLineGapAndExtendsPastParagraphBounds() throws {
        let (p, para) = paragraphPresenter(
            runs: [
                ["id": 10, "parent": 2, "paint": true, "props": ["text": "Upper"], "handlers": ["press"],
                 "style": ["font_size": 20.0, "line_height": 2.0, "hit_slop_top": 12.0, "hit_slop_bottom": 5.0, "hit_slop_left": 12.0]],
                ["id": 11, "parent": 2, "paint": true, "props": ["text": "\n"], "style": ["font_size": 20.0, "line_height": 2.0]],
                ["id": 12, "parent": 2, "paint": true, "props": ["text": "Lower", "href": "https://example.test/lower"],
                 "style": ["font_size": 20.0, "line_height": 2.0, "hit_slop_top": 5.0, "hit_slop_bottom": 12.0]],
            ],
            frame: CGRect(x: 0, y: 0, width: 120, height: 80),
            holderFrame: CGRect(x: 100, y: 100, width: 120, height: 80)
        )
        let upper = try XCTUnwrap(para.inlineRects(try XCTUnwrap(p.inlineText(10))).first)
        let lower = try XCTUnwrap(para.inlineRects(try XCTUnwrap(p.inlineText(12))).first)
        XCTAssertGreaterThan(lower.minY - upper.maxY, 10, "line-height 2 leaves a gap wider than 10 pt")
        let x = upper.midX
        XCTAssertEqual(para.inlineTarget(at: CGPoint(x: x, y: upper.maxY + 3), handler: "press")?.id, 10)
        XCTAssertEqual(para.inlineLink(at: CGPoint(x: x, y: lower.minY - 3)), "https://example.test/lower")
        // Midpoint of the inter-line gap lies outside both runs' 5 pt vertical slop.
        let midGap = (upper.maxY + lower.minY) * 0.5
        XCTAssertNil(para.inlineTarget(at: CGPoint(x: x, y: midGap)))
        // Left slop reaches past the paragraph's left edge; frame stays unchanged.
        XCTAssertEqual(para.frame, CGRect(x: 0, y: 0, width: 120, height: 80))
        let outsideLeft = CGPoint(x: upper.minX - 8, y: upper.midY)
        XCTAssertFalse(para.bounds.contains(outsideLeft))
        XCTAssertTrue(para.hitBounds.contains(outsideLeft))
        let winLeft = para.convert(outsideLeft, to: window)
        XCTAssertTrue(window.hitTest(winLeft, with: nil) === para)
        XCTAssertEqual(para.inlineActivationTarget(at: outsideLeft)?.id, 10)
        // Past the 12 pt left slop hits nothing on the paragraph.
        let pastLeft = CGPoint(x: upper.minX - 16, y: upper.midY)
        XCTAssertFalse(window.hitTest(para.convert(pastLeft, to: window), with: nil) === para)
        // Paragraph overflow clips inline slop at the paragraph's own edges.
        p.apply(wireBatch([["op": "style", "id": 2, "style": ["font_size": 20.0, "line_height": 2.0, "white_space": "pre", "overflow_x": "hidden", "overflow_y": "hidden"]]]))
        XCTAssertFalse(window.hitTest(winLeft, with: nil) === para, "paragraph overflow clips inline slop")
        XCTAssertNil(para.inlineTarget(at: outsideLeft))
        // Ancestor overflow also clips inline slop.
        p.apply(wireBatch([
            ["op": "style", "id": 2, "style": ["font_size": 20.0, "line_height": 2.0, "white_space": "pre"]],
            ["op": "style", "id": 4, "style": ["overflow_x": "hidden", "overflow_y": "hidden"]],
        ]))
        XCTAssertFalse(window.hitTest(winLeft, with: nil) === para, "ancestor overflow clips inline slop")
    }

    func testInlineHitSlopStacksAsPaintedAndWebDo() throws {
        // 1) A slopped earlier run lies in front of a plain later run on the plain run's glyphs.
        let (p1, para1) = paragraphPresenter(
            runs: [
                ["id": 10, "parent": 2, "paint": true, "props": ["text": "Slop"], "handlers": ["press"],
                 "style": ["font_size": 20.0, "hit_slop_right": 20.0]],
                ["id": 11, "parent": 2, "paint": true, "props": ["text": "PlainWord"], "handlers": ["press"],
                 "style": ["font_size": 20.0]],
            ],
            frame: CGRect(x: 0, y: 0, width: 220, height: 60),
            holderFrame: CGRect(x: 40, y: 40, width: 220, height: 60)
        )
        let plainRect = try XCTUnwrap(para1.inlineRects(try XCTUnwrap(p1.inlineText(11))).first)
        XCTAssertEqual(para1.inlineTarget(at: CGPoint(x: plainRect.minX + 4, y: plainRect.midY), handler: "press")?.id, 10,
                       "slopped run stacks in front of plain sibling")
        XCTAssertEqual(para1.inlineTarget(at: CGPoint(x: plainRect.maxX - 12, y: plainRect.midY), handler: "press")?.id, 11,
                       "plain sibling still takes hits past the slop")

        // 2) Between two slopped runs, the later run in tree order lies in front,
        //    even on the earlier run's glyphs and even when the later run has no press handler.
        let (p2, para2) = paragraphPresenter(
            runs: [
                ["id": 10, "parent": 2, "paint": true, "props": ["text": "First"], "handlers": ["press"],
                 "style": ["font_size": 20.0, "hit_slop_right": 20.0]],
                ["id": 11, "parent": 2, "paint": true, "props": ["text": "Second"], "handlers": ["press"],
                 "style": ["font_size": 20.0, "hit_slop_left": 20.0]],
                ["id": 12, "parent": 2, "paint": true, "props": ["text": "Cover"],
                 "style": ["font_size": 20.0, "hit_slop_left": 20.0]],
            ],
            frame: CGRect(x: 0, y: 0, width: 260, height: 60),
            holderFrame: CGRect(x: 40, y: 40, width: 260, height: 60)
        )
        let firstRect = try XCTUnwrap(para2.inlineRects(try XCTUnwrap(p2.inlineText(10))).first)
        let secondRect = try XCTUnwrap(para2.inlineRects(try XCTUnwrap(p2.inlineText(11))).first)
        XCTAssertEqual(para2.inlineTarget(at: CGPoint(x: firstRect.maxX - 4, y: firstRect.midY), handler: "press")?.id, 11,
                       "later slopped sibling beats earlier slopped sibling")
        XCTAssertNil(para2.inlineTarget(at: CGPoint(x: secondRect.maxX - 4, y: secondRect.midY), handler: "press"),
                     "later non-pressable slopped run covers earlier pressable slopped run")
        XCTAssertEqual(para2.inlineTarget(at: CGPoint(x: secondRect.maxX - 4, y: secondRect.midY))?.id, 12)

        // 3) A plain descendant inside a slopped ancestor lies in front of its ancestor on its own glyphs,
        //    while points outside its glyphs in the ancestor's slop hit the ancestor.
        let (p3, para3) = paragraphPresenter(
            runs: [
                ["id": 10, "parent": 2, "paint": false, "props": [:], "handlers": ["press"],
                 "style": ["font_size": 20.0, "hit_slop_top": 12.0, "hit_slop_bottom": 12.0]],
                ["id": 11, "parent": 10, "paint": true, "props": ["text": "Child"], "handlers": ["press"],
                 "style": ["font_size": 20.0]],
            ],
            frame: CGRect(x: 0, y: 0, width: 200, height: 60),
            holderFrame: CGRect(x: 40, y: 40, width: 200, height: 60)
        )
        let childRect = try XCTUnwrap(para3.inlineRects(try XCTUnwrap(p3.inlineText(11))).first)
        XCTAssertEqual(para3.inlineTarget(at: CGPoint(x: childRect.midX, y: childRect.midY), handler: "press")?.id, 11,
                       "child inside slopped parent wins on its own glyphs")
        XCTAssertEqual(para3.inlineTarget(at: CGPoint(x: childRect.midX, y: childRect.minY - 6), handler: "press")?.id, 10,
                       "container run's own slop wins outside child glyphs")
        XCTAssertEqual(para3.inlineActivationTarget(at: CGPoint(x: childRect.midX, y: childRect.minY - 6))?.id, 10)
    }

    func testInlineHitSlopHonorsPointerEventsAndVisibility() throws {
        let (p, para) = paragraphPresenter(
            runs: [
                ["id": 10, "parent": 2, "paint": true, "props": ["text": "None"], "handlers": ["press"],
                 "style": ["font_size": 20.0, "pointer_events": "none", "hit_slop_top": 12.0, "hit_slop_left": 12.0]],
                ["id": 11, "parent": 2, "paint": true, "props": ["text": "Auto"], "handlers": ["press"],
                 "style": ["font_size": 20.0, "pointer_events": "auto", "hit_slop_top": 12.0, "hit_slop_right": 12.0]],
                ["id": 12, "parent": 2, "paint": true, "props": ["text": "Hidden"], "handlers": ["press"],
                 "style": ["font_size": 20.0, "visibility": "hidden", "pointer_events": "auto", "hit_slop_top": 12.0]],
            ],
            paraStyle: ["pointer_events": "none"],
            frame: CGRect(x: 0, y: 0, width: 220, height: 60),
            holderFrame: CGRect(x: 40, y: 40, width: 220, height: 60)
        )
        let noneRect = try XCTUnwrap(para.inlineRects(try XCTUnwrap(p.inlineText(10))).first)
        let autoRect = try XCTUnwrap(para.inlineRects(try XCTUnwrap(p.inlineText(11))).first)
        let hiddenRect = try XCTUnwrap(para.inlineRects(try XCTUnwrap(p.inlineText(12))).first)
        XCTAssertNil(para.inlineTarget(at: CGPoint(x: noneRect.midX, y: noneRect.minY - 4)))
        XCTAssertFalse(window.hitTest(para.convert(CGPoint(x: noneRect.minX - 6, y: noneRect.midY), to: window), with: nil) === para)
        let autoSlop = CGPoint(x: autoRect.midX, y: autoRect.minY - 6)
        XCTAssertEqual(para.inlineTarget(at: autoSlop, handler: "press")?.id, 11)
        XCTAssertTrue(window.hitTest(para.convert(autoSlop, to: window), with: nil) === para,
                      "pointer-events: auto inline slop receives hits inside a pointer-events: none paragraph")
        XCTAssertNil(para.inlineTarget(at: CGPoint(x: hiddenRect.midX, y: hiddenRect.minY - 6)),
                     "visibility: hidden inline slop is not a target")
    }
}
#endif
