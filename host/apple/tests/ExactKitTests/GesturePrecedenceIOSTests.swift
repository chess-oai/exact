#if os(iOS)
import ObjectiveC
import UIKit
import UIKit.UIGestureRecognizerSubclass
import XCTest
@testable import ExactKit
@testable import ExactDrag

/// LLP 1057.001 on UIKit: the web's `dblclick` order. Recognizer phases are set
/// by the test (UIKit synthesizes no touches for a unit test), as elsewhere.
final class GesturePrecedenceIOSTests: XCTestCase {
    override class func setUp() { super.setUp(); ExactDrag.install() } // LLP 1047.001 D4
    private var window: UIWindow!

    /// A pan whose movement the test sets.
    private final class Pan: UIPanGestureRecognizer {
        var moved = CGPoint.zero, speed = CGPoint.zero, at = CGPoint(x: 150, y: 100)
        override func location(in view: UIView?) -> CGPoint { at }
        override func translation(in view: UIView?) -> CGPoint { moved }
        override func velocity(in view: UIView?) -> CGPoint { speed }
    }

    /// A pinch whose phase the test sets.
    private final class Pinch: UIPinchGestureRecognizer {
        var phase = UIGestureRecognizer.State.possible
        override var state: UIGestureRecognizer.State { get { phase } set { phase = newValue } }
    }

    private final class Taps: UITapGestureRecognizer {
        private var phase = UIGestureRecognizer.State.possible
        override var state: UIGestureRecognizer.State { get { phase } set { phase = newValue } }
    }

    private func host(_ ops: [[String: Any]]) -> Presenter {
        let p = Presenter()
        window = UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 400))
        p.viewport.frame = window.bounds
        window.addSubview(p.viewport)
        p.apply(wireBatch(ops))
        window.makeKeyAndVisible()
        return p
    }
    private func drain() {
        let turn = expectation(description: "a main-queue turn")
        DispatchQueue.main.async { turn.fulfill() }
        wait(for: [turn], timeout: 1)
    }

    /// LLP 1005 §3: a node hearing `pointerdown`/`pointerup` carries an
    /// observer that never recognizes, so it takes nothing from a press or a
    /// scroll; its touch down and up are the two events.
    /// An iPad pointer's buttons as DOM counts them (review b5-b 1): the
    /// secondary is 2 and the middle 4, a touch's or an empty mask 1.
    func testAnIndirectPointerReportsItsButtonsAsTheWebDoes() {
        XCTAssertEqual(PointerRecognizer.domButtons(.primary), 1)
        XCTAssertEqual(PointerRecognizer.domButtons(.secondary), 2)
        XCTAssertEqual(PointerRecognizer.domButtons(.button(3)), 4)
        XCTAssertEqual(PointerRecognizer.domButtons([.primary, .secondary]), 3)
        XCTAssertEqual(PointerRecognizer.domButtons([]), 1)
    }

    func testAPointerNodeObservesItsTouchWithoutPreventingAnything() throws {
        let p = host([
            ["op": "create", "id": 1, "kind": "button", "handlers": ["press", "pointerdown", "pointerup", "pointercancel"]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 200.0, "h": 100.0]
        ])
        var log: [String] = []
        p.onPointer = { id, kind, _ in log.append("\(kind == .down ? "down" : kind == .up ? "up" : kind == .cancel ? "cancel" : "move") \(id)") }
        let node = try XCTUnwrap(p.views[1])
        let g = try XCTUnwrap(node.gestureRecognizers?.compactMap { $0 as? PointerRecognizer }.first)
        XCTAssertFalse(g.cancelsTouchesInView)
        XCTAssertFalse(g.canPrevent(UIPanGestureRecognizer()))
        XCTAssertFalse(g.canBePrevented(by: UIPanGestureRecognizer()))
        let touch = UITouch()
        g.touchesBegan([touch], with: UIEvent())
        XCTAssertEqual(log, ["down 1"])
        g.touchesMoved([touch], with: UIEvent())
        g.touchesCancelled([touch], with: UIEvent())
        XCTAssertEqual(log, ["down 1", "cancel 1"])
        // Without the handlers the observer goes.
        node.handlers = ["press"]
        node.updateContextGestures()
        XCTAssertNil(node.gestureRecognizers?.first { $0 is PointerRecognizer })
    }

    /// The touch an observer holds can end without its end reaching it (a
    /// pull-down's menu takes the tap that opened it). The next touch is
    /// observed anyway: the ended one is lifted first, as its end would have
    /// lifted it, and the observer fails at the next lift. Left possible,
    /// it kept UIKit from resetting the touch's other recognizers, and a
    /// sheet's scroll view never began another pan.
    func testAnObserverWhoseHeldTouchEndedUnseenObservesTheNextTouch() throws {
        let p = host([
            ["op": "create", "id": 1, "kind": "button", "handlers": ["press", "pointerdown", "pointerup", "pointercancel"]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 200.0, "h": 100.0]
        ])
        var log: [String] = []
        p.onPointer = { id, kind, _ in log.append("\(kind == .down ? "down" : kind == .up ? "up" : kind == .cancel ? "cancel" : "move") \(id)") }
        let node = try XCTUnwrap(p.views[1])
        let g = try XCTUnwrap(node.gestureRecognizers?.compactMap { $0 as? PointerRecognizer }.first)
        let opened = LiftedTouch()
        g.touchesBegan([opened], with: UIEvent())
        XCTAssertEqual(log, ["down 1"])
        opened.lifted = true
        let next = UITouch()
        g.touchesBegan([next], with: UIEvent())
        XCTAssertEqual(log, ["down 1", "up 1", "down 1"], "the ended touch lifted, the next one observed")
        g.touchesEnded([next], with: UIEvent())
        XCTAssertEqual(log, ["down 1", "up 1", "down 1", "up 1"])
    }

    /// A touch the observer never takes (its node is disabled) fails it when
    /// it ends: holding none, it is done, so UIKit resets the touch's other
    /// recognizers. UIKit resets a failed recognizer inside the setter outside
    /// its own dispatch, so the states it is given are recorded as they are set.
    func testAnObserverFailsWhenATouchItNeverTookEnds() throws {
        let p = host([
            ["op": "create", "id": 1, "kind": "button", "handlers": ["press", "pointerdown", "pointerup", "pointercancel"]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 200.0, "h": 100.0]
        ])
        var log: [String] = []
        p.onPointer = { id, kind, _ in log.append("\(kind == .down ? "down" : "up") \(id)") }
        let node = try XCTUnwrap(p.views[1])
        let g = try XCTUnwrap(node.gestureRecognizers?.compactMap { $0 as? PointerRecognizer }.first)
        let uikit = try XCTUnwrap(class_getInstanceMethod(UIGestureRecognizer.self, #selector(setter: UIGestureRecognizer.state)))
        let recorded = try XCTUnwrap(class_getInstanceMethod(UIGestureRecognizer.self, #selector(UIGestureRecognizer.recordedState(_:))))
        method_exchangeImplementations(uikit, recorded)
        statesSet = []
        defer { method_exchangeImplementations(uikit, recorded); statesSet = [] }
        node.props["disabled"] = "true"
        let touch = UITouch()
        g.touchesBegan([touch], with: UIEvent())
        XCTAssertEqual(log, [], "a disabled node's observer takes no touch")
        g.touchesEnded([touch], with: UIEvent())
        XCTAssertTrue(statesSet.contains { $0.recognizer === g && $0.state == .failed }, "its lift ends it")
    }

    /// A touch's offsets are from the content box layout sent: a padding the
    /// style rows cannot resolve (5% of a 400-point containing block) is 20
    /// points in, as the canvas or paragraph inside it is drawn. A made touch
    /// is at the box's corner.
    func testATouchsOffsetsAreFromTheContentBoxLayoutSent() throws {
        let p = host([
            ["op": "create", "id": 1, "kind": "view", "handlers": ["pointerdown"]],
            ["op": "style", "id": 1, "style": ["padding_left": ["pct": 5], "padding_top": 4]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 200.0, "h": 100.0],
            ["op": "fieldContent", "id": 1, "rect": [20.0, 4.0, 180.0, 96.0]]
        ])
        var samples: [PointerSample] = []
        p.onPointer = { _, _, sample in samples.append(sample) }
        let node = try XCTUnwrap(p.views[1])
        let g = try XCTUnwrap(node.gestureRecognizers?.compactMap { $0 as? PointerRecognizer }.first)
        let touch = UITouch()
        g.touchesBegan([touch], with: UIEvent())
        XCTAssertEqual(samples.last?.x, -20); XCTAssertEqual(samples.last?.y, -4)
        g.touchesCancelled([touch], with: UIEvent())
    }

    /// Nested pointer nodes: the innermost enabled one takes the touch, as
    /// on the web and macOS, and sends the down and the up to every node from
    /// it up that hears them, innermost first (Charlie, 2026-10-15); a
    /// disabled inner one passes it out.
    func testTheInnermostEnabledPointerNodeTakesTheTouch() throws {
        let p = host([
            ["op": "create", "id": 1, "kind": "view", "handlers": ["pointerdown", "pointerup"]],
            ["op": "create", "id": 2, "kind": "button", "handlers": ["pointerdown"]],
            ["op": "create", "id": 3, "kind": "view", "handlers": ["hover"]],
            ["op": "children", "id": 2, "ids": [3]], ["op": "children", "id": 1, "ids": [2]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 200.0, "h": 100.0],
            ["op": "frame", "id": 2, "x": 10.0, "y": 10.0, "w": 80.0, "h": 60.0],
            ["op": "frame", "id": 3, "x": 5.0, "y": 5.0, "w": 20.0, "h": 20.0]
        ])
        let recognizer = { (id: UInt32) in p.views[id]?.gestureRecognizers?.compactMap { $0 as? PointerRecognizer }.first }
        let outer = try XCTUnwrap(recognizer(1)), inner = try XCTUnwrap(recognizer(2))
        let touched = try XCTUnwrap(p.views[3])
        XCTAssertTrue(outer.nearer(touched), "the inner pointer node is nearer")
        XCTAssertFalse(inner.nearer(touched))
        XCTAssertFalse(outer.nearer(p.views[1]), "a touch on the outer node itself is its own")
        var log: [String] = []
        p.onPointer = { id, kind, _ in log.append("\(kind == .down ? "down" : kind == .up ? "up" : kind == .cancel ? "cancel" : "move") \(id)") }
        let touch = UITouch()
        inner.touchesBegan([touch], with: UIEvent())
        inner.touchesEnded([touch], with: UIEvent())
        XCTAssertEqual(log, ["down 2", "down 1", "up 1"])
        p.views[2]?.props["disabled"] = "true"
        XCTAssertFalse(outer.nearer(touched), "a disabled inner node passes it out")
    }

    /// `stopPropagation()` ends one dispatch and nothing else (decided under
    /// Charlie's delegation, 2026-10-15): a down stopped at the inner node
    /// never reaches the outer one, yet its up does and the inner node keeps
    /// the touch's moves.
    func testAStoppedDownStillSendsItsUpAndKeepsTheTouch() throws {
        let p = host([
            ["op": "create", "id": 1, "kind": "view", "handlers": ["pointerdown", "pointerup"]],
            ["op": "create", "id": 2, "kind": "view", "handlers": ["pointerdown", "pointermove"]],
            ["op": "children", "id": 1, "ids": [2]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 200.0, "h": 100.0],
            ["op": "frame", "id": 2, "x": 10.0, "y": 10.0, "w": 80.0, "h": 60.0]
        ])
        var log: [String] = []
        // The inner node's handler calls `stopPropagation()`: the batch it commits sets the flag.
        p.onPointer = { id, kind, _ in
            log.append("\(kind == .down ? "down" : kind == .up ? "up" : kind == .cancel ? "cancel" : "move") \(id)")
            if id == 2, kind == .down { p.propagationStopped = true }
        }
        let inner = try XCTUnwrap(p.views[2]?.gestureRecognizers?.compactMap { $0 as? PointerRecognizer }.first)
        let touch = UITouch()
        inner.touchesBegan([touch], with: UIEvent())
        inner.touchesMoved([touch], with: UIEvent())
        inner.touchesEnded([touch], with: UIEvent())
        XCTAssertEqual(log, ["down 2", "move 2", "up 1"])
        XCTAssertFalse(p.propagationStopped, "the stop was that dispatch's alone")
    }

    func testTheSecondTapStillPressesAndDblclickComesAfterIt() throws {
        let p = host([
            ["op": "create", "id": 1, "kind": "view", "handlers": ["press", "dblclick"]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 200.0, "h": 100.0]
        ])
        var log: [String] = []
        p.onPress = { log.append("press \($0)") }
        p.onDblclick = { log.append("dblclick \($0)") }
        let node = try XCTUnwrap(p.views[1])
        let recognizer = try XCTUnwrap(node.doubleRecognizer)
        XCTAssertFalse(recognizer.cancelsTouchesInView, "the second tap's touches reach the press")
        XCTAssertFalse(recognizer.delaysTouchesEnded)
        let touch: Set<UITouch> = [UITouch()]
        node.touchesBegan(touch, with: nil); node.touchesEnded(touch, with: nil)
        // UIKit may run the recognizer's action before the view's touchesEnded.
        let taps = Taps(); taps.state = .ended
        node.touchesBegan(touch, with: nil)
        node.doubleClicked(taps)
        node.touchesEnded(touch, with: nil)
        drain()
        XCTAssertEqual(log, ["press 1", "press 1", "dblclick 1"], "the web's click, click, dblclick")
    }

    /// A clip (1) holding the photo (2) and its handle (3), with `touchAction`
    /// on the handle and the clip above it. The handle has no press, so its
    /// pan and pinch are on the window and take only a touch that begins in
    /// the handle (PassingHandleIOS.swift).
    private func photo(handle: String, clip: String = "auto") -> (Presenter, NodeView) {
        let p = host([
            ["op": "create", "id": 1, "kind": "view", "style": ["touch_action": clip]],
            ["op": "create", "id": 2, "kind": "view"],
            ["op": "create", "id": 3, "kind": "view", "style": ["touch_action": handle]],
            ["op": "children", "id": 1, "ids": [2, 3]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 300.0, "h": 200.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 300.0, "h": 200.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 300.0, "h": 200.0],
            ["op": "transform-drag", "id": 3, "runtime": "1", "handleKey": "2", "target": 2, "targetKey": "4", "clip": 1, "clipKey": "6"]
        ])
        return (p, p.views[3]!)
    }

    /// UIKit's translation for a touch starts where it recognized the pan, so
    /// the handle keeps where the pan's finger touched down while no other
    /// finger has joined it, whether the two landed together or not (LLP
    /// 1002, 2026-11-23).
    func testThePhotoKeepsWhereItsPansOnlyFingerTouchedDown() throws {
        let (p, handle) = photo(handle: "none")
        let pan = try XCTUnwrap(handle.transformRecognizer), contact = try XCTUnwrap(handle.contact)
        let first = LiftedTouch(), second = LiftedTouch(), next = LiftedTouch()
        XCTAssertNil(contact.panDown, "no touch received")
        first.at = CGPoint(x: 201, y: 100)
        XCTAssertTrue(handle.gestureRecognizer(pan, shouldReceive: first), "the pan takes a finger in the handle")
        XCTAssertEqual(contact.panDown, CGPoint(x: 201, y: 100), "one finger")
        second.at = CGPoint(x: 201, y: 180)
        XCTAssertTrue(handle.gestureRecognizer(pan, shouldReceive: second), "the pan takes a second finger in the handle")
        XCTAssertNil(contact.panDown, "a second finger while the first is down")
        (first.lifted, second.lifted) = (true, true)
        next.at = CGPoint(x: 180, y: 120)
        XCTAssertTrue(handle.gestureRecognizer(pan, shouldReceive: next), "the pan takes the next finger in the handle")
        XCTAssertEqual(contact.panDown, CGPoint(x: 180, y: 120), "the next contact")
        withExtendedLifetime(p) {}
    }

    /// LLP 1057.001 §4: the binding's pan takes two fingers and a pinch rides
    /// with it — the one simultaneity, and only that pair's.
    func testThePhotoHandleHasATwoFingerPanAndASimultaneousPinch() throws {
        let (p, handle) = photo(handle: "none")
        let pan = try XCTUnwrap(handle.transformRecognizer)
        let pinch = try XCTUnwrap(handle.contact?.pinch)
        XCTAssertEqual(pan.maximumNumberOfTouches, 2)
        XCTAssertTrue(pan.view === window && pinch.view === window,
                      "both are on the handle's window: the pan on \(String(describing: pan.view)), the pinch on \(String(describing: pinch.view))")
        let panDelegate = try XCTUnwrap(pan.delegate)
        let pinchDelegate = try XCTUnwrap(pinch.delegate)
        XCTAssertTrue(panDelegate.responds(to: #selector(UIGestureRecognizerDelegate.gestureRecognizer(_:shouldRecognizeSimultaneouslyWith:))),
                      "UIKit sees the Objective-C delegate selector on NodeView")
        XCTAssertEqual(panDelegate.gestureRecognizer?(pan, shouldRecognizeSimultaneouslyWith: pinch), true, "the pan with the pinch")
        XCTAssertEqual(pinchDelegate.gestureRecognizer?(pinch, shouldRecognizeSimultaneouslyWith: pan), true, "the pinch with the pan")
        XCTAssertEqual(pinchDelegate.gestureRecognizer?(pinch, shouldRecognizeSimultaneouslyWith: UIPanGestureRecognizer()), false, "the pinch with another pan")
        XCTAssertEqual(handle.transformShouldBegin(pinch), true, "touch-action none: the app pinches")
        XCTAssertNil(handle.transformShouldBegin(UIPinchGestureRecognizer()), "not the binding's")
        withExtendedLifetime(p) {
            p.apply(wireBatch([["op": "transform-drag", "id": 3, "runtime": "1", "handleKey": "2",
                "target": NSNull(), "targetKey": NSNull(), "clip": NSNull(), "clipKey": NSNull()]]))
        }
        XCTAssertNil(handle.transformRecognizer)
        XCTAssertNil(handle.contact)
        XCTAssertTrue(pan.view == nil && pinch.view == nil,
                      "neither is on a view once unbound: the pan on \(String(describing: pan.view)), the pinch on \(String(describing: pinch.view))")
    }

    /// `pinch-zoom` is the platform's zoom (§2): where every node up allows it,
    /// the app's pinch stands aside, as a browser takes the pinch.
    func testTheAppPinchNeedsTouchActionToExcludePinchZoom() throws {
        for (handleAction, clipAction, app) in [("none", "auto", true), ("pan-x pan-y", "auto", true),
                                                ("auto", "auto", false), ("pinch-zoom", "manipulation", false),
                                                ("pan-y pinch-zoom", "auto", false), ("auto", "pan-y", true)] {
            let (p, handle) = photo(handle: handleAction, clip: clipAction)
            let pinch = try XCTUnwrap(handle.contact?.pinch)
            XCTAssertEqual(handle.transformShouldBegin(pinch), app, "\(handleAction) under \(clipAction)")
            XCTAssertEqual(handle.transformShouldBegin(try XCTUnwrap(handle.transformRecognizer)), true, "the pan is unaffected")
            withExtendedLifetime(p) {}
        }
    }

    /// LLP 1057.001 §4: the agent's recognized pinch must also refuse handles whose `touch-action`
    /// allows `pinch-zoom`, matching real touches (`--touch platform`).
    func testRecognizedPinchRequiresTouchActionToExcludePinchZoom() throws {
        for (handleAction, clipAction, allowed) in [("auto", "auto", false), ("manipulation", "auto", false),
                                                    ("pinch-zoom", "auto", false), ("pan-y pinch-zoom", "auto", false),
                                                    ("pinch-zoom pan-y", "auto", false), ("none", "auto", true),
                                                    ("pan-x pan-y", "auto", true), ("auto", "pan-y", true)] {
            let (p, handle) = photo(handle: handleAction, clip: clipAction)
            let refusal = TransformDragHold.recognizedPinch(handle, scale: 2, focal: .zero)
            if allowed {
                XCTAssertNotEqual(refusal, "pinch is disabled while touch-action allows pinch-zoom",
                                  "\(handleAction) under \(clipAction) excludes pinch-zoom")
            } else {
                XCTAssertEqual(refusal, "pinch is disabled while touch-action allows pinch-zoom",
                               "\(handleAction) under \(clipAction) must refuse recognized pinch")
            }
            withExtendedLifetime(p) {}
        }
    }

    /// The photo (clip 1, photo 2, handle 3; 300 by 150) as a page of a
    /// sideways pager (4, 300 by 200) twice its width, `touchAction` on the handle, the clip and the
    /// pager; `room` false makes the pager exactly one page wide.
    private func pagedPhoto(handle: String, clip: String = "auto", pager: String = "auto", room: Bool = true,
                            under: String? = nil, outer: String? = nil) -> (Presenter, NodeView) {
        var ops: [[String: Any]] = [
            ["op": "create", "id": 4, "kind": "view", "style": ["overflow_x": "scroll", "overflow_y": "hidden", "touch_action": pager]],
            ["op": "create", "id": 1, "kind": "view", "style": ["touch_action": clip]],
            ["op": "create", "id": 2, "kind": "view"],
            ["op": "create", "id": 3, "kind": "view", "style": ["touch_action": handle]],
            ["op": "children", "id": 4, "ids": [1]],
            ["op": "children", "id": 1, "ids": [2, 3]],
            ["op": "roots", "ids": [4]],
            ["op": "frame", "id": 4, "x": 0.0, "y": 0.0, "w": 300.0, "h": 200.0],
            ["op": "content", "id": 4, "w": room ? 600.0 : 300.0, "h": 200.0],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 300.0, "h": 150.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 300.0, "h": 150.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 300.0, "h": 150.0],
            ["op": "transform-drag", "id": 3, "runtime": "1", "handleKey": "2", "target": 2, "targetKey": "4", "clip": 1, "clipKey": "6"]
        ]
        // A node inside the handle with its own touch-action, observing the
        // pointer so hit testing finds it (a node that takes nothing is
        // passed over; a press would keep the drag from the photo outright).
        // It hangs below the handle, inside the pager, under the finger at
        // (150, 180).
        if let under {
            ops.insert(["op": "create", "id": 5, "kind": "view", "handlers": ["pointerdown"], "style": ["touch_action": under]], at: 4)
            ops.append(["op": "children", "id": 3, "ids": [5]])
            ops.append(["op": "frame", "id": 5, "x": 0.0, "y": 160.0, "w": 300.0, "h": 40.0])
        }
        // The pager as a page of an outer sideways pager (6) three pages wide.
        if let outer {
            ops.insert(["op": "create", "id": 6, "kind": "view", "style": ["overflow_x": "scroll", "overflow_y": "hidden", "touch_action": outer]], at: 0)
            ops = ops.map { $0["op"] as? String == "roots" ? ["op": "roots", "ids": [6]] : $0 }
            ops.append(["op": "children", "id": 6, "ids": [4]])
            ops.append(["op": "frame", "id": 6, "x": 0.0, "y": 0.0, "w": 300.0, "h": 200.0])
            ops.append(["op": "content", "id": 6, "w": 900.0, "h": 200.0])
        }
        let p = host(ops)
        return (p, p.views[3]!)
    }

    /// Rule 2 for the photo's pan: an axis the handle's `touch-action` names
    /// is the platform's when a scroller would take it (a pager's photo at
    /// fit, `pan-x`, pages sideways and drags to dismiss up and down); `none`,
    /// `auto` and `manipulation` keep every drag, and a pan with no direction
    /// yet is not refused.
    func testThePhotoPanLeavesThePagerTheAxesItsTouchActionNames() throws {
        let left = CGPoint(x: -300, y: 20), right = CGPoint(x: 300, y: 20), down = CGPoint(x: 20, y: 300)
        for (action, speed, begins) in [("pan-x", left, false), ("pan-x", right, false), ("pan-x", down, true),
                                        ("pan-x pinch-zoom", left, false), ("pan-left", left, true),
                                        ("pan-right", left, false), ("pan-x", .zero, true),
                                        ("pan-y", down, true), ("none", left, true), ("auto", left, true),
                                        ("manipulation", left, true)] {
            let (p, handle) = pagedPhoto(handle: action)
            let pan = Pan()
            pan.speed = speed
            handle.transformRecognizer = pan
            XCTAssertEqual(handle.transformShouldBegin(pan), begins, "\(action) at \(speed)")
            withExtendedLifetime(p) {}
        }
        // Before UIKit has a velocity, the movement that crossed the slop decides.
        let (p, handle) = pagedPhoto(handle: "pan-x")
        let pan = Pan()
        handle.transformRecognizer = pan
        pan.moved = CGPoint(x: 12, y: 2)
        XCTAssertEqual(handle.transformShouldBegin(pan), false)
        pan.moved = CGPoint(x: 2, y: 12)
        XCTAssertEqual(handle.transformShouldBegin(pan), true)
        withExtendedLifetime(p) {}
    }

    /// The yield is CSS's intersection up to a scroller that can move: an
    /// ancestor or a node under the finger that refuses the axis, a pager
    /// with nowhere to go or no pager at all leaves the drag the photo's,
    /// since nothing else would take it.
    func testThePhotoKeepsADragNoScrollerWouldTake() throws {
        let left = CGPoint(x: -300, y: 0), down = CGPoint(x: 0, y: 300)
        for (label, make, speed) in [
            ("a pan-y clip", { self.pagedPhoto(handle: "pan-x", clip: "pan-y") }, left),
            ("a none clip", { self.pagedPhoto(handle: "pan-x", clip: "none") }, left),
            ("a pan-y pager", { self.pagedPhoto(handle: "pan-x", pager: "pan-y") }, left),
            ("a none node under the finger, outside the handle", { self.pagedPhoto(handle: "pan-x", under: "none") }, left),
            ("a one-page pager", { self.pagedPhoto(handle: "pan-x", room: false) }, left),
            ("a pager that does not scroll down", { self.pagedPhoto(handle: "pan-y") }, down),
            ("no pager", { self.photo(handle: "pan-x") }, left),
        ] as [(String, () -> (Presenter, NodeView), CGPoint)] {
            let (p, handle) = make()
            let pan = Pan()
            pan.speed = speed
            pan.at = CGPoint(x: 150, y: 180)
            handle.transformRecognizer = pan
            XCTAssertEqual(handle.transformShouldBegin(pan), true, label)
            withExtendedLifetime(p) {}
        }
    }

    /// The scroller's range counts its insets, as `handsOff` does: a pager
    /// one page wide with a leading inset still scrolls sideways, so the
    /// photo yields. A pointer-observing node under the finger that allows
    /// the axis does not stop the yield.
    func testThePhotoYieldsToRangeTheInsetsMake() throws {
        let (p, handle) = pagedPhoto(handle: "pan-x", room: false)
        let pan = Pan()
        pan.speed = CGPoint(x: -300, y: 0)
        handle.transformRecognizer = pan
        XCTAssertEqual(handle.transformShouldBegin(pan), true, "no range: the photo's")
        try XCTUnwrap(p.views[4]?.scroll).contentInset = UIEdgeInsets(top: 0, left: 40, bottom: 0, right: 0)
        XCTAssertEqual(handle.transformShouldBegin(pan), false, "an inset's range: the pager's")
        let (q, under) = pagedPhoto(handle: "pan-x", under: "pan-x")
        let pan2 = Pan()
        pan2.speed = CGPoint(x: -300, y: 0)
        pan2.at = CGPoint(x: 150, y: 180)
        under.transformRecognizer = pan2
        let pager = try XCTUnwrap(q.views[4]?.scroll)
        XCTAssertTrue(pager.hitTest(CGPoint(x: 150, y: 180), with: nil) === q.views[5], "the finger reaches the child")
        XCTAssertEqual(under.transformShouldBegin(pan2), false)
        withExtendedLifetime((p, q)) {}
    }

    /// UIKit recognizes a touch's pan about ten points past where the finger
    /// landed, and the scroller under that point need not be one the touch
    /// reached. One finger's drag is asked about where it landed: beside a
    /// sideways strip in the handle and moving onto it, the photo keeps the
    /// drag, which the strip never received.
    func testThePhotoPanAsksWhichScrollerWhereItsFingerLanded() throws {
        let (p, handle) = photo(handle: "pan-x")
        // The photo 40 points into the window, and a strip (5) over the
        // handle's right half, four times its width inside.
        p.apply(wireBatch([
            ["op": "create", "id": 5, "kind": "view", "style": ["overflow_x": "scroll", "overflow_y": "hidden"]],
            ["op": "create", "id": 6, "kind": "view"],
            ["op": "children", "id": 5, "ids": [6]],
            ["op": "children", "id": 3, "ids": [5]],
            ["op": "frame", "id": 1, "x": 40.0, "y": 0.0, "w": 300.0, "h": 200.0],
            ["op": "frame", "id": 5, "x": 150.0, "y": 0.0, "w": 150.0, "h": 200.0],
            ["op": "content", "id": 5, "w": 600.0, "h": 200.0],
            ["op": "frame", "id": 6, "x": 0.0, "y": 0.0, "w": 600.0, "h": 200.0]
        ]))
        // A finger that landed at the handle's x 147 and moved right: UIKit
        // recognizes the pan at 157 and first reports it at 159, two points on.
        let pan = Pan()
        (pan.at, pan.moved, pan.speed) = (CGPoint(x: 159, y: 100), CGPoint(x: 2, y: 0), CGPoint(x: 200, y: 0))
        handle.transformRecognizer = pan
        XCTAssertEqual(handle.transformShouldBegin(pan), false, "no landing kept: the strip's, where UIKit recognized it")
        let finger = LiftedTouch()
        finger.at = CGPoint(x: 187, y: 100)
        XCTAssertTrue(handle.gestureRecognizer(pan, shouldReceive: finger), "the pan takes a finger beside the strip, at the window's x 187")
        XCTAssertEqual(handle.transformShouldBegin(pan), true, "landed beside the strip: the photo's")
        withExtendedLifetime(p) {}
    }

    /// Scroll chaining: a pager at its trailing edge hands a drag on to an
    /// outer pager that can take it, so the intersection runs on to that
    /// one's owner — the photo yields when it allows the axis and keeps the
    /// drag when it refuses, since then neither scroller would begin.
    func testThePhotoFollowsAPagerAtItsEdgeToTheOneItChainsTo() throws {
        for (outer, begins) in [("auto", false), ("none", true), ("pan-y", true)] {
            let (p, handle) = pagedPhoto(handle: "pan-x", outer: outer)
            // The photo is the inner pager's second page, the one in view.
            p.apply(wireBatch([["op": "frame", "id": 1, "x": 300.0, "y": 0.0, "w": 300.0, "h": 150.0]]))
            try XCTUnwrap(p.views[4]?.scroll).contentOffset.x = 300
            let pan = Pan()
            pan.speed = CGPoint(x: -300, y: 0)
            handle.transformRecognizer = pan
            XCTAssertEqual(handle.transformShouldBegin(pan), begins, "outer \(outer)")
            // Not at the edge, the inner pager takes it whatever the outer says.
            try XCTUnwrap(p.views[4]?.scroll).contentOffset.x = 100
            XCTAssertEqual(handle.transformShouldBegin(pan), false, "outer \(outer), mid-pager")
            withExtendedLifetime(p) {}
        }
    }

    /// A disabled scroller takes nothing (an app's hatch can turn
    /// `isScrollEnabled` off): the photo keeps the drag, or yields past it to
    /// an enabled scroller that can take it.
    func testADisabledPagerTakesNothing() throws {
        for (outer, begins) in [(nil, true), ("auto", false)] as [(String?, Bool)] {
            let (p, handle) = pagedPhoto(handle: "pan-x", outer: outer)
            try XCTUnwrap(p.views[4]?.scroll).isScrollEnabled = false
            let pan = Pan()
            pan.speed = CGPoint(x: -300, y: 0)
            handle.transformRecognizer = pan
            XCTAssertEqual(handle.transformShouldBegin(pan), begins, "outer \(outer ?? "none")")
            withExtendedLifetime(p) {}
        }
    }

    /// One direction on both sides of the yield: while UIKit has no velocity
    /// yet, the pager reads the movement that crossed the slop, as the photo
    /// does, so the sideways drag the photo steps aside from is the pager's.
    func testThePagerTakesTheDragThePhotoYieldsBeforeAVelocity() throws {
        let (p, handle) = pagedPhoto(handle: "pan-x")
        let pan = Pan()
        pan.moved = CGPoint(x: -12, y: 2)
        pan.at = CGPoint(x: 138, y: 102)
        handle.transformRecognizer = pan
        XCTAssertEqual(handle.transformShouldBegin(pan), false, "the photo yields")
        let pager = try XCTUnwrap(p.views[4]?.scroll)
        XCTAssertTrue(pager.admitsPan(velocity: .zero, translation: CGPoint(x: -12, y: 2), start: CGPoint(x: 150, y: 100)), "the pager takes it")
        XCTAssertFalse(pager.admitsPan(velocity: .zero, translation: CGPoint(x: 2, y: 12), start: CGPoint(x: 150, y: 100)), "down is the photo's")
        withExtendedLifetime(p) {}
    }

    /// Rule 6: a pan joining the binding's pinch is admitted whatever its
    /// direction, so the pair's continuation after one finger lifts (§4)
    /// survives a sideways pinch on a pager's photo.
    func testAPanJoiningThePinchIsAdmitted() throws {
        let (p, handle) = pagedPhoto(handle: "pan-x")
        let pan = Pan()
        pan.speed = CGPoint(x: -300, y: 0)
        handle.transformRecognizer = pan
        let pinch = Pinch()
        handle.contact = TransformContact(pinch)
        XCTAssertEqual(handle.transformShouldBegin(pan), false, "alone, the pager takes it")
        pinch.phase = .began
        XCTAssertEqual(handle.transformShouldBegin(pan), true, "with the pinch begun")
        pinch.phase = .changed
        XCTAssertEqual(handle.transformShouldBegin(pan), true, "and while it changes")
        withExtendedLifetime(p) {}
    }

    /// Rule 3 on UIKit: an ancestor's pan waits for a descendant's swipe to
    /// fail; never the other way, and never for a pinch.
    func testAnAncestorDragRequiresADescendantDragToFail() throws {
        let p = host([
            ["op": "create", "id": 1, "kind": "view", "handlers": ["pan"]],
            ["op": "create", "id": 2, "kind": "view", "handlers": ["swiperight"], "style": ["touch_action": "pan-y"]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 300.0, "h": 200.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 300.0, "h": 100.0]
        ])
        let outer = try XCTUnwrap(p.views[1]), inner = try XCTUnwrap(p.views[2])
        let pan = try XCTUnwrap(outer.layoutPanRecognizer), swipe = try XCTUnwrap(inner.swipeRecognizer)
        XCTAssertTrue(outer.gestureRecognizer(pan, shouldRequireFailureOf: swipe))
        XCTAssertFalse(inner.gestureRecognizer(swipe, shouldRequireFailureOf: pan))
        XCTAssertFalse(outer.gestureRecognizer(pan, shouldRequireFailureOf: UIPinchGestureRecognizer()))
        XCTAssertTrue(inner.stopsAtPress(swipe) && outer.stopsAtPress(pan))
        XCTAssertFalse(outer.stopsAtPress(UITapGestureRecognizer()))
    }

    /// LLP 1057.001 §7: a swipe waits for the navigation's screen-edge pop,
    /// and for nothing else of its class: iOS 26's content pop waits on the
    /// swipe, so waiting on it too would leave neither able to begin.
    func testASwipeWaitsForTheEdgePopOnly() throws {
        let p = host([
            ["op": "create", "id": 1, "kind": "view", "handlers": ["swiperight"]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 300.0, "h": 100.0]
        ])
        let row = try XCTUnwrap(p.views[1]), swipe = try XCTUnwrap(row.swipeRecognizer)
        let nav = UINavigationController(rootViewController: UIViewController())
        nav.loadViewIfNeeded()
        let edge = try XCTUnwrap(nav.interactivePopGestureRecognizer)
        XCTAssertTrue(row.gestureRecognizer(swipe, shouldRequireFailureOf: edge), "from the edge, back wins")
        if #available(iOS 26.0, *), let content = nav.interactiveContentPopGestureRecognizer {
            XCTAssertFalse(row.gestureRecognizer(swipe, shouldRequireFailureOf: content), "not the content pop")
        }
        let stray = UIScreenEdgePanGestureRecognizer()
        UIView().addGestureRecognizer(stray)
        XCTAssertFalse(row.gestureRecognizer(swipe, shouldRequireFailureOf: stray), "nor another edge pan")
    }

    /// Real two-finger travel and spread on a photo handle: UIKit asks the
    /// Objective-C delegate selector and recognizes the binding's pan and
    /// pinch simultaneously (LLP 1057.001 §4).
    func testRealTwoFingerPinchAndPanRecognizeSimultaneouslyOnAPhoto() throws {
        guard ProcessInfo.processInfo.environment["EXACT_TOUCH_PORT"] != nil else {
            throw missing("touch", "two real fingers must travel and spread on a photo handle")
        }
        let scene = try XCTUnwrap(hostedWindowScene())
        let p = Presenter()
        let host = UIViewController()
        let w = UIWindow(windowScene: scene)
        w.frame = w.screen.bounds; w.rootViewController = host; w.makeKeyAndVisible()
        p.viewport.frame = host.view.bounds
        host.view.addSubview(p.viewport)
        window = w
        defer { w.isHidden = true; window = nil }

        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "style": ["touch_action": "auto"]],
            ["op": "create", "id": 2, "kind": "view"],
            ["op": "create", "id": 3, "kind": "view", "style": ["touch_action": "none"]],
            ["op": "children", "id": 1, "ids": [2, 3]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 20.0, "y": 120.0, "w": 320.0, "h": 360.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 320.0, "h": 360.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 320.0, "h": 360.0],
            ["op": "transform-drag", "id": 3, "runtime": "1", "handleKey": "2", "target": 2, "targetKey": "4", "clip": 1, "clipKey": "6"]
        ]))
        p.viewport.layoutIfNeeded()
        let handle = try XCTUnwrap(p.views[3])
        let pan = try XCTUnwrap(handle.transformRecognizer)
        let pinch = try XCTUnwrap(handle.contact?.pinch)

        final class PairProbe: NSObject {
            weak var pan: UIPanGestureRecognizer?
            weak var pinch: UIPinchGestureRecognizer?
            weak var window: UIWindow?
            var panActive = false, pinchActive = false, simultaneous = false
            var maxScale: CGFloat = 1, maxShift: CGFloat = 0
            @objc func saw(_: UIGestureRecognizer) {
                guard let pan, let pinch else { return }
                let panLive = pan.state == .began || pan.state == .changed
                let pinchLive = pinch.state == .began || pinch.state == .changed
                if panLive {
                    panActive = true
                    let t = pan.translation(in: window)
                    maxShift = max(maxShift, hypot(t.x, t.y))
                }
                if pinchLive {
                    pinchActive = true
                    maxScale = max(maxScale, pinch.scale)
                }
                if panLive && pinchLive { simultaneous = true }
            }
        }
        let probe = PairProbe()
        probe.pan = pan; probe.pinch = pinch; probe.window = w
        pan.addTarget(probe, action: #selector(PairProbe.saw(_:)))
        pinch.addTarget(probe, action: #selector(PairProbe.saw(_:)))

        let runner = try TouchRunner(self)
        runner.waitForWindow(w)
        let a0 = try TouchRunner.aim(CGPoint(x: 130, y: 240), in: w)
        let b0 = try TouchRunner.aim(CGPoint(x: 190, y: 240), in: w)
        let a1 = try TouchRunner.aim(CGPoint(x: 150, y: 330), in: w)
        let b1 = try TouchRunner.aim(CGPoint(x: 290, y: 330), in: w)
        _ = try runner.ask([
            "op": "pinch",
            "screen": [try XCTUnwrap(a0["screen"]), try XCTUnwrap(b0["screen"])],
            "screenTo": [try XCTUnwrap(a1["screen"]), try XCTUnwrap(b1["screen"])],
            "over": 0.4,
            "display": try XCTUnwrap(a0["display"]),
        ])
        XCTAssertTrue(probe.panActive, "pan recognized during two-finger travel+spread")
        XCTAssertTrue(probe.pinchActive, "pinch recognized during two-finger travel+spread")
        XCTAssertTrue(probe.simultaneous, "pan and pinch recognized simultaneously")
        XCTAssertGreaterThan(probe.maxScale, 1.25, "pinch spread scale: \(probe.maxScale)")
        XCTAssertGreaterThan(probe.maxShift, 20, "pan travel shift: \(probe.maxShift)")
        withExtendedLifetime(p) {}
    }
}
/// A touch whose phase a test ends: UIKit's end of it never reached the recognizer.
private final class LiftedTouch: UITouch {
    var lifted = false, at = CGPoint.zero
    override var phase: UITouch.Phase { lifted ? .ended : .began }
    override func location(in view: UIView?) -> CGPoint { at }
}
/// The states `setState:` was given, in order, while a test swaps it in.
private var statesSet: [(recognizer: UIGestureRecognizer, state: UIGestureRecognizer.State)] = []
extension UIGestureRecognizer {
    /// Swapped with `setState:`, so this name calls UIKit's.
    @objc fileprivate func recordedState(_ state: UIGestureRecognizer.State) {
        statesSet.append((self, state))
        recordedState(state)
    }
}
#endif
