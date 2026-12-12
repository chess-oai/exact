#if os(iOS)
import UIKit
import UIKit.UIGestureRecognizerSubclass
import XCTest
@testable import ExactKit
@testable import ExactCollections

final class ReorderGroupIOSTests: XCTestCase {
    override class func setUp() { super.setUp(); ExactCollections.install() } // LLP 1047.001 D10
    private var window: UIWindow?
    override func tearDown() { window?.isHidden = true; window = nil; super.tearDown() }

    private final class Key: UIKey {
        var text = " "
        var code = UIKeyboardHIDUsage.keyboardSpacebar
        override var characters: String { text }
        override var charactersIgnoringModifiers: String { text }
        override var keyCode: UIKeyboardHIDUsage { code }
        override var modifierFlags: UIKeyModifierFlags { [] }
    }
    private final class Press: UIPress {
        let value = Key()
        override var key: UIKey? { value }
    }
    private func key(_ text: String, _ code: UIKeyboardHIDUsage, at node: NodeView) {
        let press = Press()
        press.value.text = text; press.value.code = code
        node.pressesBegan([press], with: nil)
        node.pressesEnded([press], with: nil)
    }

    private func fixture(_ calls: ReorderGroupRecorder, nested: Bool = false, gripLabel: String? = "Reorder", gripTestID: String? = "grip") -> (Presenter, NodeView) {
        let p = Presenter()
        p.viewport.frame = CGRect(x: 0, y: 0, width: 400, height: 300)
        p.reorderHost!.groupCalls = calls
        var gripProps = ["reorderFor": "col-a"]
        gripProps["testId"] = gripTestID
        gripProps["accessibilityLabel"] = gripLabel
        let entry = { (list: Int, wrapper: Int, root: Int) -> [String: Any] in
            ["view": list, "revision": 1, "scrollSequence": 0, "count": 1, "totalExtent": 40,
             "rows": [["view": wrapper, "root": root, "epoch": 7]], "correction": NSNull()]
        }
        p.apply(wireBatch([
            ["op": "collections", "items": [entry(1, 2, 3), entry(5, 6, 7)]],
            ["op": "create", "id": 9, "kind": "view", "style": nested ? ["overflow_y": "scroll"] : [:]],
            ["op": "create", "id": 1, "kind": "list", "props": ["id": "col-a", "reorderGroup": "cards"], "style": ["overflow_y": "scroll"]],
            ["op": "create", "id": 2, "kind": "view"],
            ["op": "create", "id": 3, "kind": "view", "props": gripProps],
            ["op": "create", "id": 4, "kind": "text", "props": ["text": "≡"]],
            ["op": "create", "id": 5, "kind": "list", "props": ["id": "col-b", "reorderGroup": "cards"], "style": ["overflow_y": "scroll"]],
            ["op": "create", "id": 6, "kind": "view"],
            ["op": "create", "id": 7, "kind": "view", "props": ["reorderFor": "col-b"]],
            ["op": "children", "id": 9, "ids": [1, 5]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "children", "id": 2, "ids": [3]],
            ["op": "children", "id": 3, "ids": [4]],
            ["op": "children", "id": 5, "ids": [6]],
            ["op": "children", "id": 6, "ids": [7]],
            ["op": "roots", "ids": [9]],
            ["op": "frame", "id": 9, "x": 0.0, "y": 0.0, "w": 400.0, "h": 200.0],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 150.0, "h": 200.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 150.0, "h": 40.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 150.0, "h": 40.0],
            ["op": "frame", "id": 4, "x": 10.0, "y": 10.0, "w": 100.0, "h": 20.0],
            ["op": "frame", "id": 5, "x": 200.0, "y": 0.0, "w": 150.0, "h": 200.0],
            ["op": "frame", "id": 6, "x": 0.0, "y": 0.0, "w": 150.0, "h": 40.0],
            ["op": "frame", "id": 7, "x": 0.0, "y": 0.0, "w": 150.0, "h": 40.0],
            ["op": "content", "id": 1, "w": 150.0, "h": 200.0],
            ["op": "content", "id": 5, "w": 150.0, "h": 200.0]
        ]))
        let window = UIWindow(frame: p.viewport.frame)
        window.addSubview(p.viewport)
        window.makeKeyAndVisible()
        self.window = window
        return (p, p.views[3]!)
    }

    /// A pan whose movement the test sets, now at `at` in the window.
    private final class Pan: UIPanGestureRecognizer {
        var moved = CGPoint.zero, speed = CGPoint.zero, at = CGPoint.zero
        override func translation(in view: UIView?) -> CGPoint { moved }
        override func velocity(in view: UIView?) -> CGPoint { speed }
        override func location(in view: UIView?) -> CGPoint { view?.convert(at, from: nil) ?? at }
    }
    /// A list's sheet that takes a drag at the list's edge.
    private final class Sheet: UIPanGestureRecognizer, SheetScrollGesture {
        func receive(_ touch: UITouch, in scroll: UIScrollView) -> Bool { false }
        func takesEdge(in scroll: UIScrollView, direction: CGPoint) -> Bool { true }
        func correctOffset(in scroll: UIScrollView) -> Bool { false }
        func listDrag(in scroll: UIScrollView) -> (start: CGFloat, atStart: Bool)? { nil }
    }
    /// A touch on `target` of the type the test names.
    private final class Contact: UITouch {
        let target: UIView, kind: UITouch.TouchType
        init(on target: UIView, _ kind: UITouch.TouchType) { self.target = target; self.kind = kind; super.init() }
        override var view: UIView? { target }
        override var window: UIWindow? { target.window }
        override var type: UITouch.TouchType { kind }
        override func location(in view: UIView?) -> CGPoint { target.convert(CGPoint(x: 4, y: 4), to: view) }
    }

    /// #1542's rule on a grouped grip (#3750): its drag starts on a move in a
    /// direction touch-action keeps from the platform, on either axis, and
    /// never while a drop holds; any other move is a scroller's. Touch-action
    /// is read as the scroller reads it, from the node hit where the move
    /// began up through the scroller that pans that way, a sheet's list
    /// included. A mouse drags at once.
    func testAGroupedGripDragStartsWhereTouchActionKeepsThePlatformPanOff() throws {
        let calls = ReorderGroupRecorder()
        let (p, grip) = fixture(calls, nested: true)
        // A column with rows to scroll, in a board that scrolls vertically too.
        p.apply(wireBatch([["op": "content", "id": 1, "w": 150.0, "h": 400.0]]))
        let card = try XCTUnwrap(p.views[2]), label = try XCTUnwrap(p.views[4]), board = try XCTUnwrap(p.views[9])
        let pan = Pan(); grip.reorderPan = pan
        pan.at = label.convert(CGPoint(x: 4, y: 4), to: nil)
        let sideways = CGPoint(x: -900, y: 30), down = CGPoint(x: 30, y: 900)
        func begins(_ speed: CGPoint) -> Bool? { pan.speed = speed; return grip.reorderShouldBegin(pan) }
        XCTAssertEqual(begins(sideways), false, "auto: a swipe sideways is the platform's")
        XCTAssertEqual(begins(down), false, "auto: a swipe down is the column's")
        grip.applyStyle(["touch_action": "pan-x"])
        XCTAssertEqual(begins(sideways), false, "pan-x: a swipe sideways is the platform's")
        XCTAssertEqual(begins(down), true, "pan-x: a vertical move is the grip's")
        pan.moved = CGPoint(x: -12, y: 2)
        XCTAssertEqual(begins(.zero), false, "with no velocity, the travel gives the direction")
        grip.applyStyle(["touch_action": "none"])
        XCTAssertEqual(begins(sideways), true)
        XCTAssertEqual(begins(down), true)
        XCTAssertEqual(grip.reorderShouldBegin(try XCTUnwrap(grip.reorderPress)), true, "the hold lifts whatever the touch-action")
        grip.applyStyle(["touch_action": "auto"])

        let finger = Contact(on: label, .direct), mouse = Contact(on: label, .indirectPointer)
        card.applyStyle(["touch_action": "none"])
        XCTAssertEqual(begins(sideways), true, "a card's none keeps every scroller off the grip in it")
        XCTAssertEqual(begins(down), true)
        card.applyStyle(["touch_action": "auto"])
        XCTAssertTrue(grip.gestureRecognizer(pan, shouldReceive: finger))
        label.applyStyle(["touch_action": "none"])
        XCTAssertEqual(begins(down), true, "the node hit where the move began counts")
        label.applyStyle(["touch_action": "auto"])

        // A node shown over the touched label since the touch landed is what
        // the column hit-tests at the move's start, and so is the grip's.
        let column = try XCTUnwrap(p.views[1]?.scroll)
        let start = { column.convert(pan.at, from: nil) }
        XCTAssertTrue(column.admitsPan(velocity: down, translation: .zero, start: start(), chain: false))
        XCTAssertEqual(begins(down), false)
        p.apply(wireBatch([
            ["op": "create", "id": 8, "kind": "view", "style": ["touch_action": "none"]],
            ["op": "children", "id": 3, "ids": [4, 8]],
            ["op": "frame", "id": 8, "x": 10.0, "y": 10.0, "w": 100.0, "h": 20.0],
        ]))
        XCTAssertFalse(column.admitsPan(velocity: down, translation: .zero, start: start(), chain: false))
        XCTAssertEqual(begins(down), true, "the column refuses the move, so the grip takes it")
        p.apply(wireBatch([["op": "children", "id": 3, "ids": [4]]]))

        board.applyStyle(["overflow_y": "scroll", "touch_action": "none"])
        XCTAssertEqual(begins(down), false, "past the column, which pans down, the board does not count")
        XCTAssertEqual(begins(sideways), true, "but nothing below it pans sideways, so it does there")
        // At its top, the column passes a move down on to the board (CSS's
        // chaining), unless the sheet it resizes takes it there.
        let outer = try XCTUnwrap(board.scroll)
        p.apply(wireBatch([["op": "content", "id": 9, "w": 400.0, "h": 400.0]]))
        outer.contentOffset.y = 50
        pan.at = label.convert(CGPoint(x: 4, y: 4), to: nil)
        XCTAssertTrue(column.chains(down), "the column chains to the board")
        XCTAssertEqual(begins(down), true, "so the board's none decides")
        try XCTUnwrap(p.views[1]).heightRecognizer = Sheet()
        XCTAssertEqual(begins(down), false, "the sheet keeps the move on the column, which pans")
        try XCTUnwrap(p.views[1]).heightRecognizer = nil
        board.applyStyle(["overflow_y": "scroll"])

        XCTAssertTrue(grip.gestureRecognizer(pan, shouldReceive: mouse))
        XCTAssertEqual(begins(sideways), true, "a mouse drags at once")
        XCTAssertEqual(begins(down), true)

        let hold = try XCTUnwrap(ReorderGroupHold(grip, point: CGPoint(x: 75, y: 20), ghost: true))
        hold.finish(cancel: false)
        XCTAssertEqual(p.reorderHost?.group?.state.phase, "holding")
        XCTAssertEqual(begins(down), false, "while the drop holds, the contact is the scroller's")
    }

    /// A board as #3750 reports it, played with real touches: two grouped
    /// columns that scroll vertically, in a row that scrolls sideways, every
    /// card a grip. A quick swipe over a card scrolls, sideways or down, and
    /// lifts nothing; a hold lifts it, and it then crosses to the other
    /// column. With `touch-action: none` on the grip or on the card around
    /// it, the same swipe lifts at once.
    func testAQuickSwipeOverAGroupedGripScrollsAndAHoldLiftsIt() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "real touches reach UIKit") }
        guard ProcessInfo.processInfo.environment["EXACT_TOUCH_PORT"] != nil else {
            throw missing("touch", "a swipe over a grip reaches UIKit's scroll and reorder recognizers")
        }
        let touch = try TouchRunner(self)
        let calls = ReorderGroupRecorder(); calls.hold = false
        let p = Presenter()
        let window = UIWindow(windowScene: scene), host = UIViewController()
        window.rootViewController = host
        window.makeKeyAndVisible()
        self.window = window
        p.viewport.frame = host.view.bounds
        host.view.addSubview(p.viewport)
        p.reorderHost!.groupCalls = calls
        let width = Double(host.view.bounds.width)
        let column = { (list: Int, wrapper: Int, grip: Int, x: Double) -> [[String: Any]] in [
            // overflow-x as CSS computes it beside a scrolling overflow-y.
            ["op": "create", "id": list, "kind": "list", "props": ["id": "col-\(list)", "reorderGroup": "cards"],
             "style": ["overflow_x": "auto", "overflow_y": "scroll"]],
            ["op": "create", "id": wrapper, "kind": "view"],
            ["op": "create", "id": grip, "kind": "view", "props": ["reorderFor": "col-\(list)"]],
            ["op": "children", "id": list, "ids": [wrapper]],
            ["op": "children", "id": wrapper, "ids": [grip]],
            ["op": "frame", "id": list, "x": x, "y": 0.0, "w": 280.0, "h": 300.0],
            ["op": "frame", "id": wrapper, "x": 0.0, "y": 0.0, "w": 280.0, "h": 70.0],
            ["op": "frame", "id": grip, "x": 0.0, "y": 0.0, "w": 280.0, "h": 70.0],
            ["op": "content", "id": list, "w": 280.0, "h": 900.0],
        ] }
        let entry = { (list: Int, wrapper: Int, grip: Int) -> [String: Any] in
            ["view": list, "revision": 1, "scrollSequence": 0, "count": 1, "totalExtent": 900,
             "rows": [["view": wrapper, "root": grip, "epoch": 7]], "correction": NSNull()]
        }
        p.apply(wireBatch([
            ["op": "collections", "items": [entry(1, 2, 3), entry(5, 6, 7)]],
            ["op": "create", "id": 9, "kind": "view", "style": ["overflow_x": "scroll", "overflow_y": "hidden"]],
        ] + column(1, 2, 3, 16) + column(5, 6, 7, 312) + [
            ["op": "children", "id": 9, "ids": [1, 5]],
            ["op": "roots", "ids": [9]],
            ["op": "frame", "id": 9, "x": 0.0, "y": 300.0, "w": width, "h": 300.0],
            ["op": "content", "id": 9, "w": 2 * width + 200, "h": 300.0],
        ]))
        let board = try XCTUnwrap(p.views[9]?.scroll), list = try XCTUnwrap(p.views[1]?.scroll)
        let grip = try XCTUnwrap(p.views[3])
        touch.waitForWindow(window)

        let card = grip.convert(CGPoint(x: 200, y: 35), to: window)
        func drag(by delta: CGVector, press: Double, velocity: Double) throws {
            var request = try TouchRunner.aim(card, in: window)
            let end = try TouchRunner.aim(CGPoint(x: card.x + delta.dx, y: card.y + delta.dy), in: window)
            request.merge(["op": "drag", "to": end["point"]!, "screenTo": end["screen"]!,
                           "velocity": velocity, "press": press, "hold": 0.05]) { _, new in new }
            XCTAssertEqual(try touch.ask(request)["done"] as? Bool, true)
        }
        func reset() {
            board.setContentOffset(.zero, animated: false)
            list.setContentOffset(.zero, animated: false)
            calls.log = []
        }

        try drag(by: CGVector(dx: -160, dy: 0), press: 0.02, velocity: 1200)
        waitFor("the swipe sideways scrolls the board", cap: 5) { board.contentOffset.x > 40 }
        XCTAssertEqual(calls.log, [], "a quick swipe sideways lifts nothing")
        XCTAssertNil(p.reorderHost?.group)

        reset()
        try drag(by: CGVector(dx: 0, dy: -160), press: 0.02, velocity: 1200)
        waitFor("the swipe up scrolls the column", cap: 5) { list.contentOffset.y > 40 }
        XCTAssertEqual(calls.log, [], "a quick swipe up lifts nothing")
        XCTAssertNil(p.reorderHost?.group)

        reset()
        try drag(by: CGVector(dx: 124, dy: 10), press: 0.8, velocity: 400)
        waitFor("the held card lands", cap: 5) { p.reorderHost?.group == nil }
        XCTAssertEqual(calls.log.first, "begin 3 ghost", "the hold lifts the card")
        XCTAssertTrue(calls.log.contains("into 5"), "the lifted card crosses to the other column: \(calls.log)")
        XCTAssertEqual(calls.log.suffix(2), ["drop", "finish"])

        reset()
        grip.applyStyle(["touch_action": "none"])
        try drag(by: CGVector(dx: -160, dy: 0), press: 0.02, velocity: 1200)
        waitFor("the swiped card lands", cap: 5) { p.reorderHost?.group == nil }
        XCTAssertEqual(calls.log.first, "begin 3 ghost", "touch-action none: the swipe lifts at once")
        XCTAssertEqual(board.contentOffset.x, 0, accuracy: 0.5, "and the board stays")

        reset()
        grip.applyStyle(["touch_action": "auto"])
        try XCTUnwrap(p.views[2]).applyStyle(["touch_action": "none"])
        try drag(by: CGVector(dx: -160, dy: 0), press: 0.02, velocity: 1200)
        waitFor("the card swiped in its none card lands", cap: 5) { p.reorderHost?.group == nil }
        XCTAssertEqual(calls.log.first, "begin 3 ghost", "the card's none keeps the board off: the swipe lifts at once")
        XCTAssertEqual(board.contentOffset.x, 0, accuracy: 0.5, "and the board stays")
    }

    /// At its last pixel read back a ULP off the grid's value (UIKit hands
    /// 5/3 back as 1.6666666666666665), a scroller can scroll no further
    /// toward that edge, so autoscroll passes to its ancestor (PixelGrid.same;
    /// Astra's audit on the smooth-correction livelock).
    func testAScrollerAtItsLastPixelReadBackOffTheGridCannotScrollOn() throws {
        let (p, _) = fixture(ReorderGroupRecorder(), nested: true)
        let inner = try XCTUnwrap(p.views[1]?.scroll)
        inner.traitOverrides.displayScale = 3
        inner.updateTraitsIfNeeded()
        inner.contentInsetAdjustmentBehavior = .never
        inner.contentInset = .zero
        // A grid offset UIKit reads back off the grid (the precondition, shown here), made the last one.
        var last: CGFloat?
        for k in 1...600 {
            let y = CGFloat(k) / 3 // (100 + k/3 is handed back exactly on this simulator; 5/3 is not)
            inner.contentSize.height = inner.bounds.height + y
            inner.contentOffset.y = PixelGrid.offset(CGPoint(x: 0, y: y), in: inner).y
            if inner.contentOffset.y != PixelGrid.offset(CGPoint(x: 0, y: y), in: inner).y { last = y; break }
        }
        guard let y = last else { throw XCTSkip("this display hands every grid offset back exactly at 3x: nothing to drive") }
        let candidate = ReorderScroller(scroll: inner, vertical: true, rect: .zero)
        XCTAssertFalse(candidate.canScroll(toward: 1), "at its last pixel (\(y), read back \(inner.contentOffset.y))")
        XCTAssertTrue(candidate.canScroll(toward: -1))
        window?.isHidden = true
    }

    func testTheFingerCanEnterTheDestinationByFivePoints() throws {
        let calls = ReorderGroupRecorder()
        let (presenter, grip) = fixture(calls)
        let hold = try XCTUnwrap(ReorderGroupHold(grip, point: CGPoint(x: 140, y: 20), ghost: true))
        XCTAssertTrue(hold.move(CGPoint(x: 205, y: 20)))
        XCTAssertEqual(calls.log.last, "into 5")
        XCTAssertTrue(presenter.reorderHost?.group === hold)
        hold.cancel()
    }

    func testAutoscrollPassesAFractionalInnerLimitToItsAncestor() throws {
        for scale in [2, 3] as [CGFloat] {
            let (p, grip) = fixture(ReorderGroupRecorder(), nested: true)
            let inner = try XCTUnwrap(p.views[1]?.scroll), outer = try XCTUnwrap(p.views[9]?.scroll)
            for scroll in [inner, outer] {
                scroll.traitOverrides.displayScale = scale
                scroll.updateTraitsIfNeeded()
                XCTAssertEqual(scroll.traitCollection.displayScale, scale)
                scroll.contentInsetAdjustmentBehavior = .never
                scroll.contentInset.bottom = 0.3
            }
            inner.contentSize.height = 300
            outer.contentSize.height = 400
            inner.contentOffset.y = 100
            let candidate = ReorderScroller(scroll: inner, vertical: true, rect: .zero)
            XCTAssertFalse(candidate.canScroll(toward: 1), "the last reachable pixel is 100 at both scales")
            XCTAssertFalse(candidate.scroll(by: 10), "a snapped-away request did not move")
            let hold = try XCTUnwrap(ReorderGroupHold(grip, point: CGPoint(x: 75, y: 190), ghost: false))
            XCTAssertTrue(hold.move(CGPoint(x: 75, y: 190)))
            let deadline = Date(timeIntervalSinceNow: 1)
            while outer.contentOffset.y == 0 && Date() < deadline {
                RunLoop.main.run(mode: .default, before: Date(timeIntervalSinceNow: 0.05))
            }
            XCTAssertGreaterThan(outer.contentOffset.y, 0, "the eligible ancestor must autoscroll")
            XCTAssertEqual(inner.contentOffset.y, 100, accuracy: 1e-6)
            hold.cancel()
            window?.isHidden = true
        }
    }

    func testAGroupedGripIsASequentialHardwareKeyboardStop() throws {
        let (p, grip) = fixture(ReorderGroupRecorder())
        XCTAssertTrue(grip.canBecomeFirstResponder)
        XCTAssertTrue(p.moveFocus(backward: false))
        XCTAssertTrue(grip.isFirstResponder)
    }

    func testAGroupedBoxGripIsOneAccessibilityButton() throws {
        guard Presenter.axRuntimeLoaded else { throw missing("accessibility", "read the reorder grip's UIKit accessibility tree") }
        let calls = ReorderGroupRecorder()
        calls.hold = false
        let (p, grip) = fixture(calls)
        let elements = try XCTUnwrap(p.axElements(roots: [p.viewport])["elements"] as? [[String: Any]])
        let matches = elements.filter { $0["testId"] as? String == "grip" }
        XCTAssertEqual(matches.count, 1)
        let element = try XCTUnwrap(matches.first)
        XCTAssertEqual(element["role"] as? String, "button")
        XCTAssertEqual(element["name"] as? String, "Reorder")
        XCTAssertFalse(elements.contains { $0["name"] as? String == "≡" })
        XCTAssertTrue(grip.isAccessibilityElement)
        XCTAssertTrue(grip.accessibilityTraits.contains(.button))
        XCTAssertEqual(grip.accessibilityLabel, "Reorder")

        let moves = ["Move earlier", "Move later", "Move to previous list", "Move to next list"]
        XCTAssertEqual(element["actions"] as? [String], moves)
        let actions = try XCTUnwrap(grip.accessibilityCustomActions)
        XCTAssertEqual(actions.map(\.name), moves)
        let later = try XCTUnwrap(actions.first { $0.name == "Move later" })
        XCTAssertEqual(later.actionHandler?(later), true)
        XCTAssertEqual(calls.log, ["begin 3", "step 2", "drop", "finish"])

        p.views[7]?.handlers = ["press"]
        p.apply(wireBatch([
            ["op": "props", "id": 7, "set": ["id": "reset", "accessibilityLabel": "Reset"]],
            ["op": "props", "id": 4, "set": ["id": "caption", "text": "Reorder cards"]],
            ["op": "props", "id": 3, "set": ["accessibilityLabelledBy": "caption", "accessibilityActions": "reset"]]
        ]))
        XCTAssertEqual(grip.accessibilityLabel, "Reorder cards")
        XCTAssertEqual(grip.accessibilityCustomActions?.map(\.name), moves + ["Reset"])
        p.apply(wireBatch([["op": "props", "id": 4, "set": ["text": "Move this card"]]]))
        XCTAssertEqual(grip.accessibilityLabel, "Move this card")

        p.apply(wireBatch([
            ["op": "props", "id": 3, "clear": ["accessibilityLabel", "accessibilityLabelledBy"]],
            ["op": "create", "id": 8, "kind": "image", "props": ["imageSource": "symbol:sf/square.and.arrow.up", "symbolName": "square.and.arrow.up"], "style": ["font_size": 17]],
            ["op": "children", "id": 3, "ids": [8]]
        ]))
        let share = try XCTUnwrap(UIImage(systemName: "square.and.arrow.up")?.accessibilityLabel)
        XCTAssertEqual(grip.accessibilityLabel, share)
    }

    func testAGroupedBoxGripFollowsItsHandlersAndListGroup() {
        let (p, grip) = fixture(ReorderGroupRecorder(), gripLabel: nil)
        XCTAssertTrue(grip.accessibilityTraits.contains(.button))
        XCTAssertEqual(grip.accessibilityLabel, "≡")
        p.apply(wireBatch([["op": "props", "id": 3, "set": ["accessibilityDisabled": "true"]]]))
        XCTAssertTrue(grip.accessibilityTraits.contains(.notEnabled))
        grip.handlers = ["press"]
        XCTAssertFalse(grip.isAccessibilityElement)
        XCTAssertFalse(grip.accessibilityTraits.contains(.button))
        grip.handlers = []
        XCTAssertTrue(grip.isAccessibilityElement)
        XCTAssertTrue(grip.accessibilityTraits.contains(.button))

        p.apply(wireBatch([["op": "props", "id": 1, "clear": ["reorderGroup"]]]))
        XCTAssertFalse(grip.isAccessibilityElement)
        XCTAssertFalse(grip.accessibilityTraits.contains(.button))
        XCTAssertNil(grip.accessibilityCustomActions)
        p.apply(wireBatch([["op": "props", "id": 1, "set": ["reorderGroup": "cards"]]]))
        XCTAssertTrue(grip.isAccessibilityElement)
        XCTAssertTrue(grip.accessibilityTraits.contains(.button))

        p.apply(wireBatch([["op": "props", "id": 3, "set": ["accessibilityRole": "img", "accessibilityLabel": "Reorder"]]]))
        XCTAssertTrue(grip.isAccessibilityElement)
        XCTAssertTrue(grip.accessibilityTraits.contains(.image))
        XCTAssertFalse(grip.accessibilityTraits.contains(.button))
    }

    func testAnUnlabelledBoxGripLosesItsNameWhenItBecomesAProgressBar() {
        let (p, grip) = fixture(ReorderGroupRecorder(), gripLabel: nil, gripTestID: nil)
        XCTAssertEqual(grip.accessibilityLabel, "≡")
        p.apply(wireBatch([["op": "props", "id": 3, "set": ["accessibilityRole": "progressbar", "accessibilityValueNow": "50"]]]))
        XCTAssertTrue(grip.isAccessibilityElement)
        XCTAssertNotNil(grip.accessibilityValue)
        XCTAssertNotEqual(grip.accessibilityLabel, "≡")
    }

    func testHardwareKeysLiftMoveAndDropWithoutAGhost() throws {
        let calls = ReorderGroupRecorder(); calls.hold = false
        let (p, grip) = fixture(calls)
        grip.applyProps(set: ["tabIndex": "0"], clear: [])
        XCTAssertTrue(grip.becomeFirstResponder())
        key(" ", .keyboardSpacebar, at: grip)
        XCTAssertEqual(calls.log, ["begin 3"])
        XCTAssertNil(p.reorderHost!.group?.ghost)
        key(UIKeyCommand.inputUpArrow, .keyboardUpArrow, at: grip)
        key(UIKeyCommand.inputDownArrow, .keyboardDownArrow, at: grip)
        key(UIKeyCommand.inputLeftArrow, .keyboardLeftArrow, at: grip)
        key(UIKeyCommand.inputRightArrow, .keyboardRightArrow, at: grip)
        key("\r", .keyboardReturnOrEnter, at: grip)
        XCTAssertEqual(calls.log, ["begin 3", "step 1", "step 2", "step 3", "step 4", "drop", "finish"])
        XCTAssertNil(p.reorderHost!.group)
        XCTAssertTrue(p.views[7]?.isFirstResponder == true, "the landed grip keeps the keyboard")
    }

    func testTheListIdCancelsItsKeyboardReorder() throws {
        let calls = ReorderGroupRecorder(), (p, grip) = fixture(calls)
        p.views[1]?.applyProps(set: ["id": "backlog"], clear: [])
        grip.applyProps(set: ["reorderFor": "backlog", "tabIndex": "0"], clear: [])
        XCTAssertTrue(grip.becomeFirstResponder())
        key(" ", .keyboardSpacebar, at: grip)
        p.reorders.cancel("done")
        XCTAssertTrue(p.reorders.groupActive)
        p.reorders.cancel("backlog")
        XCTAssertNil(p.reorderHost!.group)
        p.reorders.cancel("backlog")
        XCTAssertEqual(calls.log, ["begin 3", "cancel", "finish"])
    }

    func testEscapeCancelsAndAnAuthoredKeyHandlerKeepsItsKeys() throws {
        let calls = ReorderGroupRecorder(), (p, grip) = fixture(calls)
        grip.applyProps(set: ["tabIndex": "0"], clear: [])
        XCTAssertTrue(grip.becomeFirstResponder())
        key(" ", .keyboardSpacebar, at: grip)
        key(UIKeyCommand.inputEscape, .keyboardEscape, at: grip)
        XCTAssertEqual(calls.log, ["begin 3", "cancel", "finish"])
        XCTAssertNil(p.reorderHost!.group)
        calls.log = []
        grip.handlers = ["key"]
        var heard: [UInt32] = []
        p.onKey = { id, _ in heard.append(id) }
        key(" ", .keyboardSpacebar, at: grip)
        XCTAssertEqual(heard, [3])
        XCTAssertTrue(calls.log.isEmpty)
    }

    func testAGripNamingAnotherListTakesNoKeysOrReorderGroup() throws {
        let calls = ReorderGroupRecorder(), (p, grip) = fixture(calls)
        XCTAssertNotNil(grip.reorderGroupList)
        XCTAssertTrue(grip.canBecomeFirstResponder)

        p.apply(wireBatch([["op": "props", "id": 3, "set": ["reorderFor": "col-b"]]]))
        XCTAssertNil(grip.reorderGroupList)
        XCTAssertFalse(grip.canBecomeFirstResponder)

        p.apply(wireBatch([["op": "props", "id": 3, "set": ["reorderFor": "col-a"]]]))
        XCTAssertNotNil(grip.reorderGroupList)
        p.apply(wireBatch([["op": "props", "id": 1, "set": ["id": "renamed"]]]))
        XCTAssertNil(grip.reorderGroupList)
        XCTAssertFalse(grip.canBecomeFirstResponder)
    }

    /// A grouped `section` or `article` grip becomes an implicit button matching the web,
    /// and `aria-pressed`, `aria-expanded`, `aria-selected`, and `aria-current` apply on it.
    func testSectionAndArticleGripsAndAriaButtonStatesMatchWeb() throws {
        guard Presenter.axRuntimeLoaded else { throw missing("accessibility", "read the reorder grip's UIKit accessibility tree") }
        let (p, grip) = fixture(ReorderGroupRecorder())

        for tag in ["section", "article"] {
            p.apply(wireBatch([["op": "props", "id": 3, "set": ["semanticTag": tag]]]))
            XCTAssertTrue(grip.isAccessibilityElement, tag)
            XCTAssertTrue(grip.accessibilityTraits.contains(.button), tag)
            XCTAssertEqual(grip.accessibilityLabel, "Reorder", tag)
            XCTAssertEqual(grip.accessibilityCustomActions?.count, 4, tag)
        }

        // aria-pressed, aria-expanded, aria-selected, aria-current on the implicit button.
        p.apply(wireBatch([["op": "props", "id": 3, "set": [
            "accessibilityPressed": "true",
            "accessibilityExpanded": "true",
            "accessibilitySelected": "true",
        ]]]))
        XCTAssertTrue(grip.accessibilityTraits.contains(.button))
        XCTAssertTrue(grip.accessibilityTraits.contains(.toggleButton))
        XCTAssertTrue(grip.accessibilityTraits.contains(.selected))
        XCTAssertEqual(grip.accessibilityValue, "1")
        if #available(iOS 18, *) {
            XCTAssertEqual(grip.accessibilityExpandedStatus, .expanded)
        }

        let elements = try XCTUnwrap(p.axElements(roots: [p.viewport])["elements"] as? [[String: Any]])
        let ax = try XCTUnwrap(elements.first { $0["testId"] as? String == "grip" })
        let states = try XCTUnwrap(ax["states"] as? [String: Any])
        XCTAssertEqual(ax["role"] as? String, "button")
        XCTAssertEqual(states["pressed"] as? Bool, true)
        XCTAssertEqual(states["selected"] as? Bool, true)
        if #available(iOS 18, *) { XCTAssertEqual(states["expanded"] as? Bool, true) }

        // aria-current also sets .selected when aria-selected is cleared.
        p.apply(wireBatch([["op": "props", "id": 3, "set": ["accessibilityCurrent": "page", "accessibilityPressed": "mixed"], "clear": ["accessibilitySelected"]]]))
        XCTAssertTrue(grip.accessibilityTraits.contains(.selected))
        XCTAssertEqual(grip.accessibilityValue, "2")

        // Losing grip button eligibility drops derived button, toggle, and selected traits.
        grip.handlers = ["press"]
        XCTAssertFalse(grip.isAccessibilityElement)
        XCTAssertFalse(grip.accessibilityTraits.contains(.button))
        XCTAssertFalse(grip.accessibilityTraits.contains(.toggleButton))
        XCTAssertFalse(grip.accessibilityTraits.contains(.selected))
    }
}
#endif
