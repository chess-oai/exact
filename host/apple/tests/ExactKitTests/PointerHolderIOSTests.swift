#if os(iOS)
import UIKit
import UIKit.UIGestureRecognizerSubclass
import XCTest
@testable import ExactKit

/// LLP 1005 §3 / #2778 Behaviour 4 on UIKit: removing or moving a pressed
/// descendant keeps a mounted ancestor's pointer drag alive through `pointermove`
/// and the real `pointerup` (or `pointercancel`), hands off active contacts when
/// an inner pointer holder leaves or hides (`display: none`), keeps multi-touch
/// fingers independent, and cancels surviving holders when a begun `pan` node
/// retires or becomes inert.
final class PointerHolderIOSTests: XCTestCase {
    private final class MockTouch: UITouch {
        let target: UIView
        var windowPoint: CGPoint
        var mockPhase: UITouch.Phase = .began
        var mockType: UITouch.TouchType
        init(_ target: UIView, at windowPoint: CGPoint, type: UITouch.TouchType = .direct) {
            self.target = target
            self.windowPoint = windowPoint
            self.mockType = type
            super.init()
        }
        override var view: UIView? { target }
        override var phase: UITouch.Phase { mockPhase }
        override var type: UITouch.TouchType { mockType }
        override func location(in view: UIView?) -> CGPoint {
            guard let view else { return windowPoint }
            return view.convert(windowPoint, from: nil)
        }
    }

    private final class MockEvent: UIEvent {
        var active: Set<UITouch>
        init(_ active: Set<UITouch>) { self.active = active; super.init() }
        override var allTouches: Set<UITouch>? { active }
    }

    private var window: UIWindow?

    override func tearDown() {
        window?.isHidden = true
        window = nil
        super.tearDown()
    }

    private func makePresenter() -> Presenter {
        let p = Presenter()
        let win = UIWindow(frame: CGRect(x: 0, y: 0, width: 420, height: 320))
        let host = UIViewController()
        win.rootViewController = host
        p.viewport.frame = win.bounds
        host.view.addSubview(p.viewport)
        win.makeKeyAndVisible()
        window = win
        return p
    }

    private func recognizer(_ node: NodeView) throws -> PointerRecognizer {
        try XCTUnwrap(node.gestureRecognizers?.compactMap { $0 as? PointerRecognizer }.first, "PointerRecognizer on #\(node.id)")
    }

    func testMountedBoardSurvivesCardAndLabelRemovalOnMoveAndDown() throws {
        let p = makePresenter()
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "handlers": ["pointerdown", "pointermove", "pointerup", "pointercancel"]],
            ["op": "create", "id": 2, "kind": "view"],
            ["op": "create", "id": 3, "kind": "view"],
            ["op": "create", "id": 4, "kind": "view", "handlers": ["press"]],
            ["op": "create", "id": 5, "kind": "text", "props": ["text": "Card"]],
            ["op": "children", "id": 1, "ids": [2, 3]],
            ["op": "children", "id": 2, "ids": [4]],
            ["op": "children", "id": 4, "ids": [5]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 360, "h": 140],
            ["op": "frame", "id": 2, "x": 0, "y": 0, "w": 160, "h": 120],
            ["op": "frame", "id": 3, "x": 180, "y": 0, "w": 160, "h": 120],
            ["op": "frame", "id": 4, "x": 10, "y": 10, "w": 120, "h": 60],
            ["op": "frame", "id": 5, "x": 10, "y": 10, "w": 80, "h": 30],
        ]))
        let board = try XCTUnwrap(p.views[1])
        let card = try XCTUnwrap(p.views[4])
        let label = try XCTUnwrap(p.views[5])
        let boardRec = try recognizer(board)
        var events: [String] = [], presses: [UInt32] = []
        p.onPress = { presses.append($0) }
        p.onPointer = { id, kind, _ in
            events.append("\(id):\(kind)")
            if kind == .move, p.views[4] != nil {
                // Move card into list #3 as a fresh node (#6), destroying #4 and #5.
                p.apply(wireBatch([
                    ["op": "create", "id": 6, "kind": "view", "handlers": ["press"]],
                    ["op": "children", "id": 2, "ids": []],
                    ["op": "children", "id": 3, "ids": [6]],
                    ["op": "frame", "id": 6, "x": 10, "y": 10, "w": 120, "h": 60],
                    ["op": "destroy", "id": 5],
                    ["op": "destroy", "id": 4],
                ]))
            }
        }

        let start = label.convert(CGPoint(x: 20, y: 15), to: nil)
        let t = MockTouch(label, at: start)
        let ev = MockEvent([t])
        boardRec.touchesBegan([t], with: ev)
        label.touchesBegan([t], with: ev)
        card.touchesBegan([t], with: ev)
        XCTAssertTrue(card.hasPressContact)
        XCTAssertTrue(p.isTouchedSource(label))
        XCTAssertTrue(p.isTouchedSource(card))

        t.mockPhase = .moved
        t.windowPoint = CGPoint(x: start.x + 20, y: start.y)
        boardRec.touchesMoved([t], with: ev)
        XCTAssertNil(p.views[4])
        XCTAssertFalse(card.hasPressContact, "destroying card cancels its press contact")

        t.windowPoint = CGPoint(x: start.x + 200, y: start.y)
        boardRec.touchesMoved([t], with: ev)
        t.mockPhase = .ended
        boardRec.touchesEnded([t], with: ev)
        card.touchesEnded([t], with: ev)

        XCTAssertEqual(events, ["1:down", "1:move", "1:move", "1:up"])
        XCTAssertEqual(presses, [], "removed card must not fire ghost press on lift")
        XCTAssertTrue(boardRec.idle)
        XCTAssertFalse(p.isTouchedSource(label))

        // Synchronous removal during `pointerdown` also cancels press and keeps board drag alive.
        let cardDone = try XCTUnwrap(p.views[6])
        events.removeAll()
        p.onPointer = { id, kind, _ in
            events.append("\(id):\(kind)")
            if kind == .down, p.views[6] != nil {
                p.apply(wireBatch([
                    ["op": "children", "id": 3, "ids": []],
                    ["op": "destroy", "id": 6],
                ]))
            }
        }
        let t2 = MockTouch(cardDone, at: cardDone.convert(CGPoint(x: 20, y: 15), to: nil))
        let ev2 = MockEvent([t2])
        boardRec.touchesBegan([t2], with: ev2)
        cardDone.touchesBegan([t2], with: ev2)
        XCTAssertFalse(cardDone.hasPressContact)
        t2.mockPhase = .moved
        t2.windowPoint.x += 25
        boardRec.touchesMoved([t2], with: ev2)
        t2.mockPhase = .ended
        boardRec.touchesEnded([t2], with: ev2)
        cardDone.touchesEnded([t2], with: ev2)
        XCTAssertEqual(events, ["1:down", "1:move", "1:up"])
        XCTAssertEqual(presses, [])
    }

    func testDescendantPointerHolderRemovalAndDisplayNoneHandOffToSurvivingAncestor() throws {
        // Subcase A: inner holder removes itself on pointermove; outer adopts and delivers real pointerup (no cancel).
        do {
            let p = makePresenter()
            p.apply(wireBatch([
                ["op": "create", "id": 1, "kind": "view", "handlers": ["pointerdown", "pointerup", "pointercancel"]],
                ["op": "create", "id": 2, "kind": "view", "handlers": ["pointerdown", "pointermove", "pointerup", "pointercancel"]],
                ["op": "create", "id": 3, "kind": "view", "props": ["testId": "card"]],
                ["op": "children", "id": 1, "ids": [2]],
                ["op": "children", "id": 2, "ids": [3]],
                ["op": "roots", "ids": [1]],
                ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 360, "h": 200],
                ["op": "frame", "id": 2, "x": 10, "y": 10, "w": 240, "h": 100],
                ["op": "frame", "id": 3, "x": 10, "y": 10, "w": 120, "h": 60],
            ]))
            let outer = try XCTUnwrap(p.views[1]), inner = try XCTUnwrap(p.views[2]), card = try XCTUnwrap(p.views[3])
            let outerRec = try recognizer(outer), innerRec = try recognizer(inner)
            var log: [String] = []
            p.onPointer = { id, kind, _ in
                log.append("\(id):\(kind)")
                if id == 2, kind == .move {
                    p.apply(wireBatch([
                        ["op": "children", "id": 1, "ids": []],
                        ["op": "destroy", "id": 3],
                        ["op": "destroy", "id": 2],
                    ]))
                }
            }
            let t = MockTouch(card, at: card.convert(CGPoint(x: 20, y: 20), to: nil))
            let ev = MockEvent([t])
            // Outer receives touchesBegan first, then inner (tests standby -> owner promotion).
            outerRec.touchesBegan([t], with: ev)
            innerRec.touchesBegan([t], with: ev)
            t.mockPhase = .moved; t.windowPoint.x += 15
            innerRec.touchesMoved([t], with: ev)
            outerRec.touchesMoved([t], with: ev)
            // UIKit cancels/resets innerRec after inner leaves the window; must NOT emit pointercancel to outer.
            innerRec.touchesCancelled([t], with: ev)
            innerRec.reset()

            t.windowPoint.x += 30
            outerRec.touchesMoved([t], with: ev)
            t.mockPhase = .ended
            outerRec.touchesEnded([t], with: ev)
            XCTAssertEqual(log, ["2:down", "1:down", "2:move", "1:up"])
            XCTAssertTrue(outerRec.idle)
            XCTAssertTrue(innerRec.idle)
        }

        // Subcase B: inner holder synchronously destroys itself during `pointerdown` (both recognizer orders).
        for innerFirst in [true, false] {
            let p = makePresenter()
            p.apply(wireBatch([
                ["op": "create", "id": 1, "kind": "view", "handlers": ["pointerdown", "pointerup", "pointercancel"]],
                ["op": "create", "id": 2, "kind": "view", "handlers": ["pointerdown", "pointerup", "pointercancel"]],
                ["op": "children", "id": 1, "ids": [2]],
                ["op": "roots", "ids": [1]],
                ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 300, "h": 160],
                ["op": "frame", "id": 2, "x": 10, "y": 10, "w": 140, "h": 80],
            ]))
            let outer = try XCTUnwrap(p.views[1]), inner = try XCTUnwrap(p.views[2])
            let outerRec = try recognizer(outer), innerRec = try recognizer(inner)
            var log: [String] = []
            p.onPointer = { id, kind, _ in
                log.append("\(id):\(kind)")
                if id == 2, kind == .down {
                    p.apply(wireBatch([["op": "children", "id": 1, "ids": []], ["op": "destroy", "id": 2]]))
                }
            }
            let t = MockTouch(inner, at: inner.convert(CGPoint(x: 20, y: 20), to: nil))
            let ev = MockEvent([t])
            if innerFirst {
                innerRec.touchesBegan([t], with: ev)
                outerRec.touchesBegan([t], with: ev)
            } else {
                outerRec.touchesBegan([t], with: ev)
                innerRec.touchesBegan([t], with: ev)
            }
            innerRec.touchesCancelled([t], with: ev)
            t.mockPhase = .ended
            outerRec.touchesEnded([t], with: ev)
            XCTAssertEqual(log, ["2:down", "1:down", "1:up"], "innerFirst=\(innerFirst)")
            XCTAssertTrue(outerRec.idle)
        }

        // Subcase C: display="none" on inner board mid-drag stops inner board while visible outer still hears pointerup.
        do {
            let p = makePresenter()
            p.apply(wireBatch([
                ["op": "create", "id": 1, "kind": "view", "handlers": ["pointerdown", "pointerup", "pointercancel"]],
                ["op": "create", "id": 2, "kind": "view", "handlers": ["pointerdown", "pointermove", "pointerup", "pointercancel"]],
                ["op": "create", "id": 3, "kind": "view", "props": ["testId": "card"]],
                ["op": "children", "id": 1, "ids": [2]],
                ["op": "children", "id": 2, "ids": [3]],
                ["op": "roots", "ids": [1]],
                ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 360, "h": 200],
                ["op": "frame", "id": 2, "x": 10, "y": 10, "w": 240, "h": 100],
                ["op": "frame", "id": 3, "x": 10, "y": 10, "w": 120, "h": 60],
            ]))
            let outer = try XCTUnwrap(p.views[1]), board = try XCTUnwrap(p.views[2]), card = try XCTUnwrap(p.views[3])
            let outerRec = try recognizer(outer), boardRec = try recognizer(board)
            var log: [String] = []
            p.onPointer = { id, kind, _ in
                log.append("\(id):\(kind)")
                if id == 2, kind == .move {
                    p.apply(wireBatch([["op": "style", "id": 2, "style": ["display": "none"]]]))
                }
            }
            let t = MockTouch(card, at: card.convert(CGPoint(x: 20, y: 20), to: nil))
            let ev = MockEvent([t])
            outerRec.touchesBegan([t], with: ev)
            boardRec.touchesBegan([t], with: ev)
            t.mockPhase = .moved; t.windowPoint.x += 10
            boardRec.touchesMoved([t], with: ev)
            outerRec.touchesMoved([t], with: ev)
            boardRec.touchesCancelled([t], with: ev)
            t.windowPoint.x += 20
            outerRec.touchesMoved([t], with: ev)
            t.mockPhase = .ended
            outerRec.touchesEnded([t], with: ev)
            XCTAssertEqual(log, ["2:down", "1:down", "2:move", "1:up"])
            XCTAssertTrue(outerRec.idle)
        }
    }

    func testRemovedSelfHolderDisabledInertAndPointerEventsNone() throws {
        // 1. Removed sole holder hears nothing more (`down` + `move`, zero `up`, zero `cancel`).
        do {
            let p = makePresenter()
            p.apply(wireBatch([
                ["op": "create", "id": 1, "kind": "view"],
                ["op": "create", "id": 2, "kind": "view", "handlers": ["pointerdown", "pointermove", "pointerup", "pointercancel"]],
                ["op": "children", "id": 1, "ids": [2]],
                ["op": "roots", "ids": [1]],
                ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 300, "h": 160],
                ["op": "frame", "id": 2, "x": 10, "y": 10, "w": 120, "h": 60],
            ]))
            let card = try XCTUnwrap(p.views[2])
            let rec = try recognizer(card)
            var log: [String] = []
            p.onPointer = { id, kind, _ in
                log.append("\(id):\(kind)")
                if kind == .move { p.apply(wireBatch([["op": "children", "id": 1, "ids": []], ["op": "destroy", "id": 2]])) }
            }
            let t = MockTouch(card, at: card.convert(CGPoint(x: 20, y: 20), to: nil))
            let ev = MockEvent([t])
            rec.touchesBegan([t], with: ev)
            t.mockPhase = .moved; t.windowPoint.x += 15
            rec.touchesMoved([t], with: ev)
            rec.touchesCancelled([t], with: ev)
            t.mockPhase = .ended
            rec.touchesEnded([t], with: ev)
            XCTAssertEqual(log, ["2:down", "2:move"])
            XCTAssertTrue(rec.idle)
        }

        // 2. inert=true on board mid-drag cancels board immediately and ignores later moves/up.
        do {
            let p = makePresenter()
            p.apply(wireBatch([
                ["op": "create", "id": 1, "kind": "view", "handlers": ["pointerdown", "pointermove", "pointerup", "pointercancel"]],
                ["op": "create", "id": 2, "kind": "view", "props": ["testId": "card"]],
                ["op": "children", "id": 1, "ids": [2]],
                ["op": "roots", "ids": [1]],
                ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 300, "h": 160],
                ["op": "frame", "id": 2, "x": 10, "y": 10, "w": 120, "h": 60],
            ]))
            let board = try XCTUnwrap(p.views[1]), card = try XCTUnwrap(p.views[2])
            let rec = try recognizer(board)
            var step = 0, log: [String] = []
            p.onPointer = { id, kind, _ in
                log.append("\(id):\(kind)")
                if kind == .move {
                    if step == 0 {
                        step = 1
                        p.apply(wireBatch([["op": "children", "id": 1, "ids": []], ["op": "destroy", "id": 2]]))
                    } else if step == 1 {
                        step = 2
                        p.apply(wireBatch([["op": "props", "id": 1, "set": ["inert": "true"], "clear": []]]))
                    }
                }
            }
            let t = MockTouch(card, at: card.convert(CGPoint(x: 20, y: 20), to: nil))
            let ev = MockEvent([t])
            rec.touchesBegan([t], with: ev)
            t.mockPhase = .moved; t.windowPoint.x += 10
            rec.touchesMoved([t], with: ev)
            XCTAssertEqual(log, ["1:down", "1:move"])
            t.windowPoint.x += 10
            rec.touchesMoved([t], with: ev)
            XCTAssertEqual(log, ["1:down", "1:move", "1:move", "1:cancel"])
            t.windowPoint.x += 10
            rec.touchesMoved([t], with: ev)
            t.mockPhase = .ended
            rec.touchesEnded([t], with: ev)
            XCTAssertEqual(log, ["1:down", "1:move", "1:move", "1:cancel"])
            XCTAssertTrue(rec.idle)
        }

        // 3. pointer-events: none on board with pointer-events: auto on card starts on card and survives card removal.
        do {
            let p = makePresenter()
            p.apply(wireBatch([
                ["op": "create", "id": 1, "kind": "view", "style": ["pointer_events": "none"], "handlers": ["pointerdown", "pointermove", "pointerup", "pointercancel"]],
                ["op": "create", "id": 2, "kind": "view", "style": ["pointer_events": "auto"]],
                ["op": "children", "id": 1, "ids": [2]],
                ["op": "roots", "ids": [1]],
                ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 300, "h": 160],
                ["op": "frame", "id": 2, "x": 10, "y": 10, "w": 120, "h": 60],
            ]))
            let board = try XCTUnwrap(p.views[1]), card = try XCTUnwrap(p.views[2])
            let hit = p.viewport.hitTest(card.convert(CGPoint(x: 20, y: 20), to: p.viewport), with: nil)
            XCTAssertTrue(hit === card)
            let rec = try recognizer(board)
            var log: [String] = []
            p.onPointer = { id, kind, _ in
                log.append("\(id):\(kind)")
                if kind == .move, p.views[2] != nil {
                    p.apply(wireBatch([["op": "children", "id": 1, "ids": []], ["op": "destroy", "id": 2]]))
                }
            }
            let t = MockTouch(card, at: card.convert(CGPoint(x: 20, y: 20), to: nil))
            let ev = MockEvent([t])
            rec.touchesBegan([t], with: ev)
            t.mockPhase = .moved; t.windowPoint.x += 15
            rec.touchesMoved([t], with: ev)
            t.windowPoint.x += 15
            rec.touchesMoved([t], with: ev)
            t.mockPhase = .ended
            rec.touchesEnded([t], with: ev)
            XCTAssertEqual(log, ["1:down", "1:move", "1:move", "1:up"])
        }
    }

    func testMultiTouchIndependentSurvivalAcrossChildAndHolderRemovalAndInert() throws {
        let p = makePresenter()
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "view", "handlers": ["pointerdown", "pointermove", "pointerup", "pointercancel"]],
            ["op": "create", "id": 3, "kind": "view", "props": ["testId": "card1"]],
            ["op": "create", "id": 4, "kind": "view", "handlers": ["pointerdown", "pointermove", "pointerup", "pointercancel"]],
            ["op": "create", "id": 5, "kind": "view", "props": ["testId": "card2"]],
            ["op": "children", "id": 1, "ids": [2, 4]],
            ["op": "children", "id": 2, "ids": [3]],
            ["op": "children", "id": 4, "ids": [5]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 400, "h": 200],
            ["op": "frame", "id": 2, "x": 0, "y": 0, "w": 180, "h": 140],
            ["op": "frame", "id": 3, "x": 10, "y": 10, "w": 120, "h": 80],
            ["op": "frame", "id": 4, "x": 200, "y": 0, "w": 180, "h": 140],
            ["op": "frame", "id": 5, "x": 10, "y": 10, "w": 120, "h": 80],
        ]))
        let board1 = try XCTUnwrap(p.views[2]), card1 = try XCTUnwrap(p.views[3])
        let board2 = try XCTUnwrap(p.views[4]), card2 = try XCTUnwrap(p.views[5])
        let rec1 = try recognizer(board1), rec2 = try recognizer(board2)
        var log: [String] = []
        p.onPointer = { id, kind, sample in log.append("\(id):\(kind)#\(sample.id)") }

        let t1 = MockTouch(card1, at: card1.convert(CGPoint(x: 20, y: 20), to: nil))
        let t2 = MockTouch(card2, at: card2.convert(CGPoint(x: 20, y: 20), to: nil))
        rec1.touchesBegan([t1], with: MockEvent([t1]))
        rec2.touchesBegan([t2], with: MockEvent([t1, t2]))

        // Remove card1 and card2 while both fingers are down: both drags survive independently.
        p.apply(wireBatch([
            ["op": "children", "id": 2, "ids": []],
            ["op": "children", "id": 4, "ids": []],
            ["op": "destroy", "id": 3],
            ["op": "destroy", "id": 5],
        ]))
        t1.mockPhase = .moved; t1.windowPoint.x += 15
        rec1.touchesMoved([t1], with: MockEvent([t1, t2]))
        t2.mockPhase = .moved; t2.windowPoint.x += 15
        rec2.touchesMoved([t2], with: MockEvent([t1, t2]))

        // Making board1 inert cancels ONLY finger 1; finger 2 on board2 keeps moving and lifts normally.
        p.apply(wireBatch([["op": "props", "id": 2, "set": ["inert": "true"], "clear": []]]))
        XCTAssertTrue(rec1.idle)
        XCTAssertFalse(rec2.idle)

        t2.windowPoint.x += 20
        rec2.touchesMoved([t2], with: MockEvent([t2]))
        t2.mockPhase = .ended
        rec2.touchesEnded([t2], with: MockEvent([t2]))
        XCTAssertTrue(rec2.idle)
        XCTAssertEqual(log, ["2:down#2", "4:down#3", "2:move#2", "4:move#3", "2:cancel#2", "4:move#3", "4:up#3"])
    }

    func testBegunPanRemovalAndInertCancelSurvivingHolderWhileLiftPreservesUp() throws {
        // Subcase A: begun ContactLayoutPan node destroyed mid-pan cancels surviving ancestor pointer holder.
        do {
            let p = makePresenter()
            p.apply(wireBatch([
                ["op": "create", "id": 1, "kind": "view", "handlers": ["pointerdown", "pointerup", "pointercancel"]],
                ["op": "create", "id": 2, "kind": "view", "handlers": ["pan", "panrelease"]],
                ["op": "children", "id": 1, "ids": [2]],
                ["op": "roots", "ids": [1]],
                ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 300, "h": 160],
                ["op": "frame", "id": 2, "x": 10, "y": 10, "w": 180, "h": 80],
            ]))
            let host = try XCTUnwrap(p.views[1]), panNode = try XCTUnwrap(p.views[2])
            let hostRec = try recognizer(host)
            let panRec = try XCTUnwrap(panNode.layoutPanRecognizer as? ContactLayoutPan)
            var log: [String] = []
            p.onPointer = { id, kind, _ in log.append("\(id):\(kind)") }
            p.onPanRelease = { id, vx, vy in log.append("rel:\(id):\(Int(vx)),\(Int(vy))") }

            let t = MockTouch(panNode, at: panNode.convert(CGPoint(x: 20, y: 20), to: nil))
            let ev = MockEvent([t])
            hostRec.touchesBegan([t], with: ev)
            panRec.touchesBegan([t], with: ev)
            panNode.layoutPanOrigin = .zero // pan has begun

            // Destroying panNode mid-pan must cancel host's pointer contact with zero panrelease on removed node.
            p.apply(wireBatch([["op": "children", "id": 1, "ids": []], ["op": "destroy", "id": 2]]))
            t.mockPhase = .ended
            hostRec.touchesEnded([t], with: ev)
            XCTAssertEqual(log, ["1:down", "1:cancel"])
        }

        // Subcase B: begun ContactLayoutPan node becomes inert mid-pan -> pointercancel BEFORE panRelease(0, 0).
        do {
            let p = makePresenter()
            p.apply(wireBatch([
                ["op": "create", "id": 1, "kind": "view", "handlers": ["pointerdown", "pointerup", "pointercancel"]],
                ["op": "create", "id": 2, "kind": "view", "handlers": ["pan", "panrelease"]],
                ["op": "children", "id": 1, "ids": [2]],
                ["op": "roots", "ids": [1]],
                ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 300, "h": 160],
                ["op": "frame", "id": 2, "x": 10, "y": 10, "w": 180, "h": 80],
            ]))
            let host = try XCTUnwrap(p.views[1]), panNode = try XCTUnwrap(p.views[2])
            let hostRec = try recognizer(host)
            let panRec = try XCTUnwrap(panNode.layoutPanRecognizer as? ContactLayoutPan)
            var log: [String] = []
            p.onPointer = { id, kind, _ in log.append("\(id):\(kind)") }
            p.onPanRelease = { id, vx, vy in log.append("rel:\(id):\(Int(vx)),\(Int(vy))") }

            let t = MockTouch(panNode, at: panNode.convert(CGPoint(x: 20, y: 20), to: nil))
            let ev = MockEvent([t])
            hostRec.touchesBegan([t], with: ev)
            panRec.touchesBegan([t], with: ev)
            panNode.layoutPanOrigin = .zero

            p.apply(wireBatch([["op": "props", "id": 2, "set": ["inert": "true"], "clear": []]]))
            t.mockPhase = .ended
            hostRec.touchesEnded([t], with: ev)
            XCTAssertEqual(log, ["1:down", "1:cancel", "rel:2:0,0"])
        }

        // Subcase C: begun pan removed during `pointerup` at lift preserves `pointerup` with zero `pointercancel`.
        do {
            let p = makePresenter()
            p.apply(wireBatch([
                ["op": "create", "id": 1, "kind": "view", "handlers": ["pointerdown", "pointerup", "pointercancel"]],
                ["op": "create", "id": 2, "kind": "view", "handlers": ["pan", "panrelease"]],
                ["op": "children", "id": 1, "ids": [2]],
                ["op": "roots", "ids": [1]],
                ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 300, "h": 160],
                ["op": "frame", "id": 2, "x": 10, "y": 10, "w": 180, "h": 80],
            ]))
            let host = try XCTUnwrap(p.views[1]), panNode = try XCTUnwrap(p.views[2])
            let hostRec = try recognizer(host)
            let panRec = try XCTUnwrap(panNode.layoutPanRecognizer as? ContactLayoutPan)
            var log: [String] = []
            p.onPointer = { id, kind, _ in
                log.append("\(id):\(kind)")
                if kind == .up {
                    p.apply(wireBatch([["op": "children", "id": 1, "ids": []], ["op": "destroy", "id": 2]]))
                }
            }
            let t = MockTouch(panNode, at: panNode.convert(CGPoint(x: 20, y: 20), to: nil))
            let ev = MockEvent([t])
            hostRec.touchesBegan([t], with: ev)
            panRec.touchesBegan([t], with: ev)
            panNode.layoutPanOrigin = .zero
            t.mockPhase = .ended
            hostRec.touchesEnded([t], with: ev)
            XCTAssertEqual(log, ["1:down", "1:up"])
        }
    }

    func testAgentPhasedDragSurvivesChildRemovalAndCancelsInertOrRetiredPan() throws {
        let session = ExactApp.shared.makeSession(label: "agent-holder")
        defer { session.destroy() }
        let p = session.presenter
        let win = UIWindow(frame: CGRect(x: 0, y: 0, width: 420, height: 320))
        let host = UIViewController()
        win.rootViewController = host
        p.viewport.frame = win.bounds
        host.view.addSubview(p.viewport)
        win.makeKeyAndVisible()
        window = win
        let agent = Agent(session: session)

        // Subcase A: plain finger drag removes pressed card on move; board hears moves + real up, zero ghost press.
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "handlers": ["pointerdown", "pointermove", "pointerup", "pointercancel"]],
            ["op": "create", "id": 2, "kind": "view", "props": ["testId": "card"], "handlers": ["press"]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 320, "h": 140],
            ["op": "frame", "id": 2, "x": 10, "y": 10, "w": 120, "h": 60],
        ]))
        var log: [String] = [], presses: [UInt32] = []
        p.onPress = { presses.append($0) }
        p.onPointer = { id, kind, _ in
            log.append("\(id):\(kind)")
            if kind == .move, p.views[2] != nil {
                p.apply(wireBatch([["op": "children", "id": 1, "ids": []], ["op": "destroy", "id": 2]]))
            }
        }
        _ = agent.recognizedPan("down", ["id": 2])
        _ = agent.recognizedPan("move", ["dx": 15.0, "dy": 0.0])
        _ = agent.recognizedPan("move", ["dx": 20.0, "dy": 0.0])
        _ = agent.recognizedPan("up", [:])
        XCTAssertEqual(log, ["1:down", "1:move", "1:move", "1:up"])
        XCTAssertEqual(presses, [])

        // Subcase B: board made inert during agent finger move cancels immediately.
        log.removeAll()
        p.apply(wireBatch([
            ["op": "create", "id": 3, "kind": "view", "props": ["testId": "card2"]],
            ["op": "children", "id": 1, "ids": [3]],
            ["op": "frame", "id": 3, "x": 10, "y": 10, "w": 120, "h": 60],
        ]))
        p.onPointer = { id, kind, _ in
            log.append("\(id):\(kind)")
            if kind == .move {
                p.apply(wireBatch([["op": "props", "id": 1, "set": ["inert": "true"], "clear": []]]))
            }
        }
        _ = agent.recognizedPan("down", ["id": 3])
        let moveReply = agent.recognizedPan("move", ["dx": 15.0, "dy": 0.0])
        XCTAssertEqual(moveReply?["cancelled"] as? Bool, true)
        XCTAssertNil(agent.recognizedPan("up", [:]))
        XCTAssertEqual(log, ["1:down", "1:move", "1:cancel"])

        // Subcase C: begun pan removed mid-move cancels surviving ancestor immediately.
        log.removeAll()
        p.apply(wireBatch([
            ["op": "props", "id": 1, "set": [:], "clear": ["inert"]],
            ["op": "create", "id": 4, "kind": "view", "props": ["testId": "pan-box"], "handlers": ["pan", "panrelease"]],
            ["op": "children", "id": 1, "ids": [4]],
            ["op": "frame", "id": 4, "x": 10, "y": 10, "w": 160, "h": 60],
        ]))
        p.onPointer = { id, kind, _ in log.append("\(id):\(kind)") }
        p.onPan = { id, _, _ in
            log.append("pan:\(id)")
            p.apply(wireBatch([["op": "children", "id": 1, "ids": []], ["op": "destroy", "id": 4]]))
        }
        p.onPanRelease = { id, _, _ in log.append("rel:\(id)") }
        _ = agent.recognizedPan("down", ["id": 4])
        let panMove = agent.recognizedPan("move", ["dx": 30.0, "dy": 0.0, "ms": 32.0])
        XCTAssertEqual(panMove?["cancelled"] as? Bool, true)
        XCTAssertEqual(log, ["1:down", "1:move", "pan:4", "1:cancel"])
    }

    /// #3312: a quick tap in a scrollable list whose `pointerup` handler (or an out-of-band refresh
    /// with no pointer handlers at all) replaces row 10 with pooled same-shaped row 20 before
    /// `UIScrollView` flushes the delayed content touch must press nothing; a fresh tap presses row 20.
    func testQuickTapWhosePointerUpOrRefreshReplacesRowDoesNotPressReplacementRow() throws {
        func collections(_ rowId: Int) -> [String: Any] {
            ["op": "collections", "items": [["view": 1, "revision": 1, "scrollSequence": 0, "count": 50, "totalExtent": 2000,
                "rows": [["view": rowId, "root": rowId, "epoch": 1]], "correction": NSNull()]]]
        }
        func rowOps(_ base: Int) -> [[String: Any]] {
            [["op": "create", "id": base, "kind": "view", "handlers": ["press"], "props": ["testId": "row-\(base)"]],
             ["op": "create", "id": base + 1, "kind": "text", "props": ["text": "Item \(base)"]],
             ["op": "create", "id": base + 2, "kind": "control", "handlers": ["press"],
              "props": ["type": "button", "title": "Go \(base)"]],
             ["op": "children", "id": base, "ids": [base + 1, base + 2]],
             ["op": "frame", "id": base, "x": 0.0, "y": 0.0, "w": 300.0, "h": 60.0],
             ["op": "frame", "id": base + 1, "x": 12.0, "y": 10.0, "w": 120.0, "h": 40.0],
             ["op": "frame", "id": base + 2, "x": 140.0, "y": 10.0, "w": 100.0, "h": 40.0]]
        }

        for mode in ["pointerup-row", "pointerup-child", "refresh-row", "refresh-child", "refresh-button"] {
            let p = Presenter()
            let win = ExactWindow(frame: CGRect(x: 0, y: 0, width: 320, height: 600))
            win.rootViewController = UIViewController()
            p.viewport.frame = win.bounds
            win.rootViewController?.view.addSubview(p.viewport)
            win.makeKeyAndVisible()
            window = win
            defer { p.reset() }

            let usesPointer = mode.hasPrefix("pointerup")
            p.apply(wireBatch([collections(10),
                ["op": "create", "id": 1, "kind": "list", "handlers": usesPointer ? ["pointerdown", "pointerup"] : [],
                 "style": ["overflow_y": "scroll"]]]
                + rowOps(10)
                + [["op": "children", "id": 1, "ids": [10]], ["op": "roots", "ids": [1]],
                   ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 300.0, "h": 300.0],
                   ["op": "content", "id": 1, "w": 300.0, "h": 2000.0]]))

            let list = try XCTUnwrap(p.views[1]), scroll = try XCTUnwrap(list.scroll)
            let stamper = try XCTUnwrap(scroll.gestureRecognizers?.compactMap { $0 as? TouchStampRecognizer }.first,
                                        "ScrollView installs passive TouchStampRecognizer independent of pointer handlers")
            let row10 = try XCTUnwrap(p.views[10]), child10 = try XCTUnwrap(p.views[11])
            let button10 = try XCTUnwrap(p.controls.controls[12] as? NativeButtonIOS)
            let hitView: UIView = mode.hasSuffix("child") ? child10 : mode.hasSuffix("button") ? button10 : row10

            var pressed: [UInt32] = [], replaced = false
            p.onPress = { pressed.append($0) }
            let replaceRow = {
                guard !replaced else { return }
                replaced = true
                p.apply(wireBatch([collections(20),
                    ["op": "destroy", "id": 10], ["op": "destroy", "id": 11], ["op": "destroy", "id": 12]]
                    + rowOps(20) + [["op": "children", "id": 1, "ids": [20]]]))
            }

            let hitPoint = hitView.convert(CGPoint(x: hitView.bounds.midX, y: hitView.bounds.midY), to: nil)
            let touch = MockTouch(hitView, at: hitPoint), event = MockEvent([touch])
            if usesPointer {
                let observer = try XCTUnwrap(list.gestureRecognizers?.compactMap { $0 as? PointerRecognizer }.first)
                p.onPointer = { id, kind, _ in if id == 1, kind == .up { replaceRow() } }
                stamper.touchesBegan([touch], with: event)
                observer.touchesBegan([touch], with: event)
                touch.mockPhase = .ended
                observer.touchesEnded([touch], with: event)
            } else {
                XCTAssertNil(list.gestureRecognizers?.first { $0 is PointerRecognizer }, "refresh path has no PointerRecognizer")
                stamper.touchesBegan([touch], with: event)
                replaceRow()
            }

            XCTAssertTrue(p.views[20] === row10, "\(mode): row 20 reused row 10's NodeView via NodePool")
            XCTAssertTrue(Presenter.touchHitStale(touch), "\(mode): touch-down stamp detects incarnation change")

            // UIScrollView now flushes the delayed content touch to the recycled view.
            touch.mockPhase = .began
            hitView.touchesBegan([touch], with: nil)
            XCTAssertFalse(row10.pressed || button10.isHighlighted, "\(mode): delayed touch must not arm row 20")
            touch.mockPhase = .ended
            hitView.touchesEnded([touch], with: nil)
            XCTAssertEqual(pressed, [], "\(mode): quick tap across row replacement must press nothing")

            // Positive control: a fresh tap on row 20 presses normally.
            let freshPoint = hitView.convert(CGPoint(x: hitView.bounds.midX, y: hitView.bounds.midY), to: nil)
            let fresh = MockTouch(hitView, at: freshPoint), freshEvent = MockEvent([fresh])
            stamper.touchesBegan([fresh], with: freshEvent)
            XCTAssertFalse(Presenter.touchHitStale(fresh))
            hitView.touchesBegan([fresh], with: nil)
            fresh.mockPhase = .ended
            hitView.touchesEnded([fresh], with: nil)
            if mode == "refresh-button" {
                // Native UIButton fires .primaryActionTriggered via UIKit's gesture pipeline; verify it armed.
                XCTAssertFalse(Presenter.touchHitStale(fresh))
            } else {
                XCTAssertEqual(pressed, [20], "\(mode): fresh tap on row 20 presses row 20")
            }
        }
    }
}
#endif
