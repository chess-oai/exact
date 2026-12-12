#if os(iOS)
import UIKit
import UIKit.UIGestureRecognizerSubclass
import XCTest
@testable import ExactKit

/// LLP 1057 §10.6 on UIKit: `layoutPanning` releases once, after the final
/// delta, at UIKit's own velocity; a cancelled pan at rest. Recognizer phases
/// are set by the test (UIKit synthesizes no touches for a unit test).
final class PanReleaseIOSTests: XCTestCase {
    private var window: UIWindow!

    private final class Pan: UIPanGestureRecognizer {
        var phase = UIGestureRecognizer.State.possible
        var moved = CGPoint.zero, speed = CGPoint.zero
        override var state: UIGestureRecognizer.State { get { phase } set { phase = newValue } }
        override func translation(in view: UIView?) -> CGPoint { moved }
        override func velocity(in view: UIView?) -> CGPoint { speed }
    }

    private func host(_ handlers: [String]) -> (Presenter, NodeView) {
        let p = Presenter()
        window = UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 400))
        p.viewport.frame = window.bounds
        window.addSubview(p.viewport)
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "handlers": handlers],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 300.0, "h": 200.0]
        ]))
        window.makeKeyAndVisible()
        return (p, p.views[1]!)
    }

    private func drive(_ node: NodeView, _ steps: [(UIGestureRecognizer.State, CGFloat)], speed: CGPoint = .zero) {
        let pan = Pan()
        pan.speed = speed
        for (state, x) in steps { pan.phase = state; pan.moved = CGPoint(x: x, y: 0); node.layoutPanning(pan) }
    }

    func testAnEndedPanReleasesOnceAfterItsFinalDeltaAtUIKitsVelocity() throws {
        let (p, node) = host(["pan", "panrelease"])
        XCTAssertNotNil(node.layoutPanRecognizer)
        var log: [String] = []
        p.onPan = { _, dx, _ in log.append("pan \(dx)") }
        p.onPanRelease = { id, vx, vy in log.append("release \(id) \(vx) \(vy)") }
        drive(node, [(.began, 10), (.changed, 30), (.ended, 45)], speed: CGPoint(x: 800, y: -20))
        XCTAssertEqual(log, ["pan 10.0", "pan 20.0", "pan 15.0", "release 1 800.0 -20.0"])
    }

    func testACancelledPanReleasesAtRest() {
        let (p, node) = host(["pan", "panrelease"])
        var releases: [[Double]] = []
        p.onPanRelease = { _, vx, vy in releases.append([vx, vy]) }
        drive(node, [(.began, 10), (.changed, 20), (.cancelled, 20)], speed: CGPoint(x: 500, y: 0))
        XCTAssertEqual(releases, [[0, 0]])
        drive(node, [(.began, 10), (.failed, 10)])
        drive(node, [(.failed, 0)])
        XCTAssertEqual(releases, [[0, 0], [0, 0]])
    }

    func testANodeWithoutPanreleaseHearsNone() {
        let (p, node) = host(["pan"])
        var pans = 0, releases = 0
        p.onPan = { _, _, _ in pans += 1 }
        p.onPanRelease = { _, _, _ in releases += 1 }
        drive(node, [(.began, 10), (.ended, 30)], speed: CGPoint(x: 300, y: 0))
        XCTAssertEqual(pans, 2)
        XCTAssertEqual(releases, 0)
    }
    private func admits(_ node: NodeView, action: String?, velocity: CGPoint, translation: CGPoint = .zero) -> Bool {
        node.style["touch_action"] = action.map(BatchValue.string)
        let pan = Pan()
        pan.speed = velocity; pan.moved = translation
        node.layoutPanRecognizer = pan
        return node.gestureRecognizerShouldBegin(pan)
    }

    func testPanYLeavesVerticalContactsToNativeScrolling() {
        let (presenter, node) = host(["pan", "panrelease"])
        withExtendedLifetime(presenter) {
            for y: CGFloat in [-200, 200] {
                XCTAssertFalse(admits(node, action: "pan-y", velocity: CGPoint(x: 12, y: y)))
                XCTAssertTrue(admits(node, action: "pan-y", velocity: CGPoint(x: y, y: 12)))
            }
        }
    }

    func testPanXLeavesHorizontalContactsToNativeScrolling() {
        let (presenter, node) = host(["pan", "panrelease"])
        withExtendedLifetime(presenter) {
            for x: CGFloat in [-200, 200] {
                XCTAssertFalse(admits(node, action: "pan-x", velocity: CGPoint(x: x, y: 12)))
                XCTAssertTrue(admits(node, action: "pan-x", velocity: CGPoint(x: 12, y: x)))
            }
        }
    }

    func testDirectionalAndCombinedTouchActionsKeepTheirNativeDirections() {
        let (presenter, node) = host(["pan", "panrelease"])
        withExtendedLifetime(presenter) {
            for (action, native) in [("pan-left", CGPoint(x: 200, y: 0)), ("pan-right", CGPoint(x: -200, y: 0)),
                                     ("pan-up", CGPoint(x: 0, y: 200)), ("pan-down", CGPoint(x: 0, y: -200))] {
                XCTAssertFalse(admits(node, action: action, velocity: native), action)
                XCTAssertTrue(admits(node, action: action, velocity: CGPoint(x: -native.x, y: -native.y)), action)
            }
            XCTAssertFalse(admits(node, action: "pan-x pan-y", velocity: CGPoint(x: 200, y: 0)))
            XCTAssertFalse(admits(node, action: "pan-y pinch-zoom", velocity: CGPoint(x: 0, y: 200)))
            XCTAssertTrue(admits(node, action: "pan-y pinch-zoom", velocity: CGPoint(x: 200, y: 0)))
        }
    }

    func testDefaultAndNoNativePanRetainExistingLayoutPanAdmission() {
        let (presenter, node) = host(["pan", "panrelease"])
        withExtendedLifetime(presenter) {
            for action: String? in [nil, "auto", "manipulation", "none", "pinch-zoom"] {
                XCTAssertTrue(admits(node, action: action, velocity: CGPoint(x: 200, y: 0)))
                XCTAssertTrue(admits(node, action: action, velocity: CGPoint(x: 0, y: 200)))
            }
        }
    }

    func testZeroVelocityUsesTranslationAndUnknownDirectionDoesNotFail() {
        let (presenter, node) = host(["pan", "panrelease"])
        withExtendedLifetime(presenter) {
            XCTAssertFalse(admits(node, action: "pan-y", velocity: .zero, translation: CGPoint(x: 0, y: 20)))
            XCTAssertTrue(admits(node, action: "pan-y", velocity: .zero, translation: CGPoint(x: 20, y: 0)))
            XCTAssertTrue(admits(node, action: "pan-y", velocity: .zero))
        }
    }

    private final class DirectTouch: UITouch {
        var point: CGPoint
        var currentPhase: UITouch.Phase
        weak var hit: UIView?
        init(_ point: CGPoint, phase: UITouch.Phase = .began, view: UIView? = nil) {
            self.point = point; self.currentPhase = phase; self.hit = view
        }
        override var type: UITouch.TouchType { .direct }
        override var phase: UITouch.Phase { currentPhase }
        override var view: UIView? { hit }
        override func location(in view: UIView?) -> CGPoint { point }
    }

    func testReportingPinchObservesAlongsideTheScrollPan() throws {
        let (_, node) = host(["pinchrelease"])
        let pinch = try XCTUnwrap(node.extras?.reportingPinch)
        let indirect = try XCTUnwrap(node.extras?.reportingIndirectPinch)
        let scroll = UIScrollView().panGestureRecognizer
        XCTAssertTrue(pinch.idle)
        XCTAssertTrue(indirect.idle)
        XCTAssertFalse(pinch.cancelsTouchesInView)
        XCTAssertFalse(pinch.delaysTouchesBegan)
        XCTAssertFalse(pinch.delaysTouchesEnded)
        XCTAssertFalse(pinch.canPrevent(scroll))
        XCTAssertFalse(pinch.canBePrevented(by: scroll))
        XCTAssertTrue(pinch.gestureRecognizer(pinch, shouldRecognizeSimultaneouslyWith: scroll))
        XCTAssertTrue(indirect.allowedTouchTypes.isEmpty)
        XCTAssertFalse(indirect.gestureRecognizer(indirect, shouldReceive: DirectTouch(CGPoint(x: 100, y: 100), view: node)))
        node.handlers = ["pinch"]
        XCTAssertTrue(node.extras?.reportingPinch === pinch)
        XCTAssertTrue(node.extras?.reportingIndirectPinch === indirect)
        node.handlers = []
        XCTAssertNil(pinch.view)
        XCTAssertNil(indirect.view)
    }

    func testReportingPinchRePairsWithSurvivingOrRestingThirdFingerAndHandlesMidPinchCancel() throws {
        let (presenter, node) = host(["pinch", "pinchrelease"])
        var events: [(UInt32, Double, Double, Double)] = []
        presenter.onClipboard = { _, kind, payload in
            let parts = payload.split(separator: ",").compactMap { Double($0) }
            if parts.count == 3 { events.append((kind, parts[0], parts[1], parts[2])) }
        }
        let pinch = try XCTUnwrap(node.extras?.reportingPinch)
        let event = UIEvent()

        // 1. Staggered lift then a new finger beside the survivor forms a second pinch.
        let f1 = DirectTouch(CGPoint(x: 100, y: 100), view: node)
        let f2 = DirectTouch(CGPoint(x: 200, y: 100), view: node)
        XCTAssertTrue(pinch.gestureRecognizer(pinch, shouldReceive: f1))
        XCTAssertTrue(pinch.gestureRecognizer(pinch, shouldReceive: f2))
        pinch.touchesBegan([f1, f2], with: event)
        XCTAssertFalse(pinch.idle)
        f1.point = CGPoint(x: 50, y: 100); f1.currentPhase = .moved
        f2.point = CGPoint(x: 250, y: 100); f2.currentPhase = .moved
        pinch.touchesMoved([f1, f2], with: event)
        XCTAssertEqual(events.last?.0, 67)
        XCTAssertEqual(events.last?.1 ?? 0, 2.0, accuracy: 0.01)
        f1.currentPhase = .ended
        pinch.touchesEnded([f1], with: event)
        XCTAssertEqual(events.filter { $0.0 == 68 }.count, 1)
        XCTAssertEqual(events.last?.1 ?? 0, 2.0, accuracy: 0.01)
        // New finger lands beside still-down f2 at (250, 100).
        let f3 = DirectTouch(CGPoint(x: 350, y: 100), view: node)
        XCTAssertTrue(pinch.gestureRecognizer(pinch, shouldReceive: f3))
        pinch.touchesBegan([f3], with: event)
        f3.point = CGPoint(x: 400, y: 100); f3.currentPhase = .moved
        pinch.touchesMoved([f3], with: event)
        XCTAssertEqual(events.last?.0, 67)
        XCTAssertEqual(events.last?.1 ?? 0, 1.5, accuracy: 0.01)
        f2.currentPhase = .ended; f3.currentPhase = .ended
        pinch.touchesEnded([f2, f3], with: event)
        XCTAssertEqual(events.filter { $0.0 == 68 }.count, 2)
        XCTAssertEqual(events.last?.1 ?? 0, 1.5, accuracy: 0.01)
        pinch.reset()
        XCTAssertTrue(pinch.idle)

        // 2. A resting third finger is retained and pairs with a fourth finger after the first pair lifts.
        events.removeAll()
        let a1 = DirectTouch(CGPoint(x: 100, y: 100), view: node)
        let a2 = DirectTouch(CGPoint(x: 200, y: 100), view: node)
        let a3 = DirectTouch(CGPoint(x: 150, y: 200), view: node)
        XCTAssertTrue(pinch.gestureRecognizer(pinch, shouldReceive: a3))
        pinch.touchesBegan([a1, a2, a3], with: event)
        a1.point = CGPoint(x: 50, y: 100); a2.point = CGPoint(x: 250, y: 100)
        pinch.touchesMoved([a1, a2], with: event)
        XCTAssertEqual(events.last?.0, 67)
        a1.currentPhase = .ended; a2.currentPhase = .ended
        pinch.touchesEnded([a1, a2], with: event)
        XCTAssertEqual(events.filter { $0.0 == 68 }.count, 1)
        let a4 = DirectTouch(CGPoint(x: 250, y: 200), view: node)
        pinch.touchesBegan([a4], with: event)
        a4.point = CGPoint(x: 350, y: 200)
        pinch.touchesMoved([a4], with: event)
        XCTAssertEqual(events.last?.0, 67)
        XCTAssertEqual(events.last?.1 ?? 0, 2.0, accuracy: 0.01)
        a3.currentPhase = .cancelled; a4.currentPhase = .cancelled
        pinch.touchesCancelled([a3, a4], with: event)
        XCTAssertEqual(events.filter { $0.0 == 68 }.count, 2)
        XCTAssertEqual(events.last?.1 ?? 0, 1.0, accuracy: 0.01)
        pinch.reset()

        // 3. Becoming ineligible mid-pinch emits one scale-1 pinchrelease and cancels.
        events.removeAll()
        let b1 = DirectTouch(CGPoint(x: 100, y: 100), view: node)
        let b2 = DirectTouch(CGPoint(x: 200, y: 100), view: node)
        pinch.touchesBegan([b1, b2], with: event)
        b1.point = CGPoint(x: 50, y: 100); b2.point = CGPoint(x: 250, y: 100)
        pinch.touchesMoved([b1, b2], with: event)
        XCTAssertEqual(events.last?.0, 67)
        node.props["disabled"] = "true"
        b2.point = CGPoint(x: 280, y: 100)
        pinch.touchesMoved([b2], with: event)
        let cancels = events.filter { $0.0 == 68 }
        XCTAssertEqual(cancels.count, 1)
        XCTAssertEqual(cancels[0].1, 1.0, accuracy: 0.01)
        node.props.removeValue(forKey: "disabled")
        b1.currentPhase = .ended; b2.currentPhase = .ended
        pinch.touchesEnded([b1, b2], with: event)
        XCTAssertEqual(events.filter { $0.0 == 68 }.count, 1)
        withExtendedLifetime(presenter) {}
    }

    func testReportingPinchNestedChildAddedMidTouchdownDoesNotBlockParent() throws {
        let presenter = Presenter()
        window = UIWindow(frame: CGRect(x: 0, y: 0, width: 320, height: 480))
        presenter.viewport.frame = window.bounds
        window.addSubview(presenter.viewport)
        presenter.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "handlers": ["pinch", "pinchrelease"]],
            ["op": "create", "id": 2, "kind": "view", "handlers": ["press"]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 320.0, "h": 480.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 320.0, "h": 480.0],
        ]))
        window.makeKeyAndVisible()
        let parent = try XCTUnwrap(presenter.views[1])
        let child = try XCTUnwrap(presenter.views[2])
        let parentPinch = try XCTUnwrap(parent.extras?.reportingPinch)
        let event = UIEvent()
        let f1 = DirectTouch(CGPoint(x: 100, y: 100), view: child)
        parentPinch.touchesBegan([f1], with: event)
        // Add a pinch listener on the child after the first touchdown.
        child.handlers = ["press", "pinch", "pinchrelease"]
        let childPinch = try XCTUnwrap(child.extras?.reportingPinch)
        let f2 = DirectTouch(CGPoint(x: 200, y: 100), view: child)
        childPinch.touchesBegan([f2], with: event)
        parentPinch.touchesBegan([f2], with: event)
        // Child only saw f2, so parent must still be allowed to begin.
        XCTAssertTrue(parentPinch.gestureRecognizerShouldBegin(parentPinch))
        // Once child actually tracks the same pair, parent yields to child.
        childPinch.touchesBegan([f1], with: event)
        XCTAssertFalse(parentPinch.gestureRecognizerShouldBegin(parentPinch))
        withExtendedLifetime(presenter) {}
    }

    func testReportingPinchDeliveryRechecksEligibilityAndIndirectControlBoundary() throws {
        let presenter = Presenter()
        window = UIWindow(frame: CGRect(x: 0, y: 0, width: 320, height: 480))
        presenter.viewport.frame = window.bounds
        window.addSubview(presenter.viewport)
        presenter.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "handlers": ["pinch", "pinchrelease"]],
            ["op": "create", "id": 2, "kind": "control"],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 320.0, "h": 480.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 320.0, "h": 480.0],
        ]))
        window.makeKeyAndVisible()
        let parent = try XCTUnwrap(presenter.views[1])
        let control = try XCTUnwrap(presenter.views[2])
        var delivered: [(UInt32, String)] = []
        presenter.onClipboard = { _, kind, payload in delivered.append((kind, payload)) }
        presenter.pinch(parent, ended: false, scale: 1.5, x: 10, y: 20)
        XCTAssertEqual(delivered.count, 1)
        // Disabling the node blocks further pinch/pinchrelease delivery.
        parent.props["disabled"] = "true"
        presenter.pinch(parent, ended: false, scale: 1.7, x: 10, y: 20)
        presenter.pinch(parent, ended: true, scale: 1.7, x: 10, y: 20)
        XCTAssertEqual(delivered.count, 1)
        // Indirect pinch over a nested control is refused; over the parent itself it begins
        // even when a direct finger is resting on ReportingPinch.
        parent.props.removeValue(forKey: "disabled")
        let pinch = try XCTUnwrap(parent.extras?.reportingPinch)
        let indirect = try XCTUnwrap(parent.extras?.reportingIndirectPinch)
        pinch.touchesBegan([DirectTouch(CGPoint(x: 100, y: 100), view: parent)], with: UIEvent())
        XCTAssertFalse(indirect.gestureRecognizerShouldBegin(indirect))
        control.removeFromSuperview()
        XCTAssertTrue(indirect.gestureRecognizerShouldBegin(indirect))
        withExtendedLifetime(presenter) {}
    }

    /// The agent's `tap … pinch` without real touches (LLP 1057.001 §5) reports to the binding a pair of fingers
    /// about the point would, 40 points to either side of it: the innermost enabled one holding both, neither
    /// through a control, beside the zoom the same pinch makes.
    func testTheAgentsRecognizedPinchReportsToTheBindingAPairWouldReach() throws {
        let session = ExactApp.shared.makeSession(label: "reporting-pinch")
        defer { session.destroy() }
        let presenter = session.presenter, agent = Agent(session: session)
        let scene = UIApplication.shared.connectedScenes.first as? UIWindowScene
        window = scene.map { UIWindow(windowScene: $0) } ?? UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 800))
        window.frame = CGRect(x: 0, y: 0, width: 400, height: 800)
        window.rootViewController = UIViewController()
        window.makeKeyAndVisible()
        // Below the window's top: a midpoint is told from the viewport's.
        presenter.viewport.frame = CGRect(x: 0, y: 40, width: 400, height: 600)
        window.rootViewController?.view.addSubview(presenter.viewport)
        presenter.apply(wireBatch([
            // The page binds the release alone; its grid binds both, around a cell and a checkbox.
            ["op": "create", "id": 1, "kind": "view", "handlers": ["pinchrelease"]],
            ["op": "create", "id": 2, "kind": "view", "handlers": ["pinch", "pinchrelease"]],
            ["op": "create", "id": 3, "kind": "view", "props": ["testId": "cell"]],
            ["op": "create", "id": 4, "kind": "control", "props": ["type": "checkbox"], "handlers": ["change"]],
            ["op": "create", "id": 5, "kind": "view", "props": ["testId": "beside"]],
            ["op": "create", "id": 6, "kind": "view", "style": ["overflow_x": "scroll", "overflow_y": "scroll", "min_zoom": 1, "max_zoom": 4]],
            ["op": "create", "id": 7, "kind": "view"],
            // A binding narrower than the pair.
            ["op": "create", "id": 8, "kind": "view", "handlers": ["pinchrelease"]],
            ["op": "children", "id": 1, "ids": [2, 5, 6, 8]],
            ["op": "children", "id": 2, "ids": [3, 4]],
            ["op": "children", "id": 6, "ids": [7]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 600.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 400.0, "h": 300.0],
            ["op": "frame", "id": 3, "x": 100.0, "y": 100.0, "w": 200.0, "h": 100.0],
            ["op": "frame", "id": 4, "x": 100.0, "y": 220.0, "w": 200.0, "h": 40.0],
            ["op": "frame", "id": 5, "x": 0.0, "y": 310.0, "w": 400.0, "h": 50.0],
            ["op": "frame", "id": 6, "x": 0.0, "y": 370.0, "w": 400.0, "h": 160.0],
            ["op": "frame", "id": 7, "x": 0.0, "y": 0.0, "w": 400.0, "h": 160.0],
            ["op": "content", "id": 6, "w": 400.0, "h": 160.0],
            ["op": "frame", "id": 8, "x": 180.0, "y": 545.0, "w": 40.0, "h": 40.0],
        ]))
        presenter.viewport.layoutIfNeeded()
        var heard: [(id: UInt32, kind: UInt32, scale: Double, x: Double, y: Double)] = []
        var checks = 0, disablesAt: Double?
        presenter.onClipboard = { [weak presenter] id, kind, payload in
            let n = payload.split(separator: ",").compactMap { Double($0) }
            guard n.count == 3 else { return }
            heard.append((id, kind, n[0], n[1], n[2]))
            if kind == 67, n[0] == disablesAt { presenter?.views[id]?.props["disabled"] = "true" }
        }
        presenter.onChecked = { _, _ in checks += 1 }
        func pinch(_ req: [String: Any]) -> [String: Any] {
            heard = []
            return agent.tap(req)
        }

        // A cell of the grid: the grid's binding hears the spread in eight moves, then its one release, at the midpoint.
        var reply = pinch(["id": 3, "pinch": 1.5])
        XCTAssertNil(reply["error"], "\(reply)")
        XCTAssertEqual(reply["tapped"] as? Int, 2)
        XCTAssertEqual(reply["delivery"] as? String, "recognized")
        XCTAssertEqual(heard.map(\.id), Array(repeating: 2, count: 9), "the innermost binding, not the page's")
        XCTAssertEqual(heard.map(\.kind), Array(repeating: 67, count: 8) + [68])
        XCTAssertEqual(heard.map(\.scale), (1...8).map { 1 + 0.0625 * Double($0) } + [1.5])
        XCTAssertTrue(heard.allSatisfy { abs($0.x - 200) < 0.01 && abs($0.y - 150) < 0.01 }, "\(heard)")

        // `at` is the midpoint from the target's top-left. A scale too small for `1 + (scale - 1)` arrives whole.
        reply = pinch(["id": 2, "pinch": 1e-20, "at": [200.0, 20.0]])
        XCTAssertNil(reply["error"], "\(reply)")
        XCTAssertEqual(heard.suffix(2).map(\.scale), [1e-20, 1e-20])
        XCTAssertTrue(heard.allSatisfy { abs($0.x - 200) < 0.01 && abs($0.y - 20) < 0.01 }, "\(heard)")
        XCTAssertNotNil(pinch(["id": 2, "pinch": 2.0, "at": [200.0, 320.0]])["error"], "a point outside the target")

        // Outside the grid the page's binding hears it, which binds the release alone. So it does about a binding
        // too narrow to hold both fingers.
        for target in [5, 8] {
            reply = pinch(["id": target, "pinch": 2.0])
            XCTAssertEqual(reply["tapped"] as? Int, 1, "\(reply)")
            XCTAssertEqual(heard.map(\.id), [1])
            XCTAssertEqual(heard.map(\.kind), [68])
            XCTAssertEqual(heard.first?.scale, 2)
        }

        // A zoomable scroller zooms, and the binding around it hears the same pair.
        reply = pinch(["id": 6, "pinch": 2.0])
        XCTAssertEqual(reply["scrollZoom"] as? Double, 2, "\(reply)")
        XCTAssertEqual(reply["tapped"] as? Int, 6)
        XCTAssertEqual(heard.map(\.id), [1])

        // A checkbox under the fingers keeps the pair from the grid around it, and the pinch presses nothing.
        reply = pinch(["id": 4, "pinch": 2.0])
        XCTAssertNotNil(reply["error"], "\(reply)")
        XCTAssertTrue(heard.isEmpty)
        XCTAssertEqual(checks, 0)

        // A grid its own action disables, at its first move or its last, hears the release a cancelled pair
        // ends on, at scale 1.
        for (at, moves) in [(1.0625, 1), (1.5, 8)] {
            disablesAt = at
            _ = pinch(["id": 3, "pinch": 1.5])
            XCTAssertEqual(heard.map(\.kind), Array(repeating: 67, count: moves) + [68])
            XCTAssertEqual(heard.last?.scale, 1)
            presenter.views[2]?.props.removeValue(forKey: "disabled")
        }

        // A disabled grid hears nothing; the enabled binding around it does.
        disablesAt = nil
        presenter.views[2]?.props["disabled"] = "true"
        reply = pinch(["id": 3, "pinch": 1.5])
        XCTAssertEqual(reply["tapped"] as? Int, 1, "\(reply)")
        XCTAssertEqual(heard.map(\.id), [1])
    }

    func testPinchLiftSuppressesStaggeredLiftFlingButAllowsMovingSurvivorOrThirdFinger() {
        let scroll = UIScrollView(frame: CGRect(x: 0, y: 0, width: 320, height: 480))
        scroll.contentSize = CGSize(width: 320, height: 2000)
        scroll.contentOffset = CGPoint(x: 0, y: 400)

        let lift = PinchLift()
        PinchLift.attach(lift, to: scroll)
        // Active pinch is not cleared by a concurrent scrollViewWillBeginDragging.
        PinchLift.clearIfEnded(for: scroll)
        // Simultaneous lift on any UIScrollView (including grouped lists/viewports): anti-fling holds.
        lift.endPair(scrolls: [scroll])
        let endedPan = Pan()
        endedPan.phase = .ended
        lift.panChanged(endedPan)
        XCTAssertTrue(PinchLift.consume(for: scroll))
        // Consumed once.
        XCTAssertFalse(PinchLift.consume(for: scroll))

        // Staggered lift with stationary survivor: anti-fling holds until noteMoved() fires.
        let staggered = PinchLift()
        staggered.endPair(scrolls: [scroll])
        let activePan = Pan()
        activePan.phase = .changed
        staggered.panChanged(activePan)
        XCTAssertTrue(staggered.endsPinch(for: scroll))
        staggered.noteMoved()
        XCTAssertFalse(staggered.endsPinch(for: scroll))

        // Third finger staying still keeps anti-fling; moving scroll past jitter restores flinging.
        let third = PinchLift()
        PinchLift.attach(third, to: scroll)
        third.endPair(scrolls: [scroll])
        scroll.panGestureRecognizer.state = .possible
        third.panChanged(activePan)
        XCTAssertTrue(third.endsPinch(for: scroll))
        scroll.contentOffset = CGPoint(x: 0, y: 520)
        XCTAssertFalse(third.endsPinch(for: scroll))
        // An ended lift left over without a willEndDragging is cleared on the next scroll start.
        PinchLift.clearIfEnded(for: scroll)
        XCTAssertFalse(PinchLift.consume(for: scroll))
    }

    /// A pair that lifts cleanly from a route's page viewport leaves the page where it is, as it leaves the session's
    /// viewport: the route controller, the page's delegate, consumes the lift as `ScrollPump` does.
    func testAPinchLiftedFromARoutesPageViewportFlingsItNowhere() throws {
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 320, height: 480))
        let (session, page) = try pinchRoute(in: window)
        defer { session.destroy(); window.isHidden = true }
        page.contentOffset.y = 400
        let lift = PinchLift()
        PinchLift.attach(lift, to: page)
        lift.endPair(scrolls: [page])
        let proposed = CGPoint(x: 0, y: 900)
        var rest = proposed
        page.delegate?.scrollViewWillEndDragging?(page, withVelocity: CGPoint(x: 0, y: 3), targetContentOffset: &rest)
        XCTAssertEqual(rest, page.contentOffset, "the delegate replaces the proposed target with the current offset")

        // A nested scroller can handle the pinch's drag, so the page only sees the next drag
        let leftover = PinchLift()
        PinchLift.attach(leftover, to: page)
        leftover.endPair(scrolls: [page])
        page.delegate?.scrollViewWillBeginDragging?(page)
        rest = proposed
        page.delegate?.scrollViewWillEndDragging?(page, withVelocity: CGPoint(x: 0, y: 3), targetContentOffset: &rest)
        XCTAssertEqual(rest, proposed, "the next drag keeps UIKit's proposed target")
    }

    func testHostedPinchPansARouteAndReleasesWithoutFlingingIt() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "real touches reach UIKit") }
        guard ProcessInfo.processInfo.environment["EXACT_TOUCH_PORT"] != nil else {
            throw missing("touch", "injected fingers pan the route during the pinch")
        }
        let touch = try TouchRunner(self)
        let window = UIWindow(windowScene: scene)
        let (session, page) = try pinchRoute(in: window)
        defer { session.destroy(); window.isHidden = true; window.rootViewController = nil; window.windowScene = nil }
        touch.waitForWindow(window)
        page.setContentOffset(CGPoint(x: 0, y: 400), animated: false)
        let before = page.contentOffset.y
        var releaseOffset: CGFloat?
        session.presenter.onClipboard = { id, kind, _ in
            if id == 3, kind == 68 { releaseOffset = page.contentOffset.y }
        }
        defer { session.presenter.onClipboard = nil }

        let (x, y) = (window.bounds.midX, window.bounds.midY)
        let startY = y + 60, endY = y - 80
        let fingers: [[String: Any]] = try [-1.0, 1.0].map { side in
            ["screen": try fixed(CGPoint(x: x + side * 45, y: startY), in: window), "press": 0.05,
             "path": [["to": try fixed(CGPoint(x: x + side * 90, y: endY), in: window), "over": 0.2, "hold": 0.0]]]
        }
        let gesture: [String: Any] = [
            "op": "fingers", "fingers": fingers,
            "display": [Double(window.screen.bounds.width), Double(window.screen.bounds.height)],
        ]
        XCTAssertEqual(try touch.ask(gesture)["done"] as? Bool, true)
        waitFor("the route's pinch release", cap: 5) { releaseOffset != nil }
        let release = try XCTUnwrap(releaseOffset)
        XCTAssertGreaterThan(release, before + 40, "the pinch moves the page before release")
        waitFor("the page to rest", cap: 5) { !page.isTracking && !page.isDragging && !page.isDecelerating }
        XCTAssertEqual(page.contentOffset.y, release, accuracy: 2, "the page stays where the pinch released it")

        let child = try XCTUnwrap(session.presenter.views[3])
        child.handlers.remove("pinchrelease")
        page.setContentOffset(CGPoint(x: 0, y: before), animated: false)
        XCTAssertEqual(try touch.ask(gesture)["done"] as? Bool, true)
        waitFor("the unhandled drag to rest", cap: 5) { !page.isTracking && !page.isDragging && !page.isDecelerating }
        XCTAssertGreaterThan(page.contentOffset.y, before + (startY - endY) + 20,
                             "without a pinch handler the page coasts beyond the fingers' travel")
    }

    private func pinchRoute(in window: UIWindow) throws -> (ExactSession, UIScrollView) {
        let session = ExactApp.shared.makeSession(label: "pinch-route")
        let host = UIViewController()
        window.rootViewController = host
        window.makeKeyAndVisible()
        let view = ExactView(session: session)
        view.frame = host.view.bounds
        host.view.addSubview(view)
        view.layoutIfNeeded()
        let size = host.view.bounds.size
        let contentHeight = size.height + 1_000
        session.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "props": ["navigationKey": "home", "navigationBack": "back"], "style": ["overflow_y": "auto"]],
            ["op": "create", "id": 2, "kind": "view", "props": ["navigationKey": "home", "navigationBar": "none"]],
            ["op": "create", "id": 3, "kind": "view", "handlers": ["pinchrelease"]],
            ["op": "children", "id": 2, "ids": [3]], ["op": "children", "id": 1, "ids": [2]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": size.width, "h": size.height],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": size.width, "h": size.height],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": size.width, "h": contentHeight],
            ["op": "content", "id": 2, "w": size.width, "h": contentHeight],
        ]))
        view.layoutIfNeeded()
        do {
            return (session, try XCTUnwrap(session.presenter.navigation.activeRouteSurface?.contentViewport))
        } catch {
            session.destroy()
            window.isHidden = true
            throw error
        }
    }

    private func hostedPinchSurface(_ scene: UIWindowScene, touch: TouchRunner) throws -> (UIWindow, Presenter, ScrollView, () -> [(UInt32, Double, Double, Double)], () -> Void) {
        let p = Presenter()
        let window = UIWindow(windowScene: scene), host = UIViewController()
        window.rootViewController = host
        window.makeKeyAndVisible()
        let size = host.view.bounds.size
        p.viewport.frame = host.view.bounds
        host.view.addSubview(p.viewport)
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "view", "style": ["overflow_y": "scroll"], "handlers": ["pinch", "pinchrelease"]],
            ["op": "create", "id": 3, "kind": "view"],
            ["op": "children", "id": 2, "ids": [3]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": size.width, "h": size.height],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": size.width, "h": size.height],
            ["op": "content", "id": 2, "w": size.width, "h": 4000.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": size.width, "h": 4000.0],
        ]))
        let scroll = try XCTUnwrap(p.views[2]?.scroll)
        scroll.setContentOffset(CGPoint(x: 0, y: 600), animated: false)
        var events: [(UInt32, Double, Double, Double)] = []
        p.onClipboard = { _, kind, payload in
            let parts = payload.split(separator: ",").compactMap { Double($0) }
            if parts.count == 3 { events.append((kind, parts[0], parts[1], parts[2])) }
        }
        touch.waitForWindow(window)
        return (window, p, scroll, { events }, { events.removeAll() })
    }

    private func fixed(_ point: CGPoint, in window: UIWindow) throws -> [Double] {
        let scene = try XCTUnwrap(window.windowScene)
        let p = window.screen.fixedCoordinateSpace.convert(point, from: scene.coordinateSpace)
        return [Double(p.x), Double(p.y)]
    }

    func testHostedPinchReportsScaleFocalPointAndSuppressesFling() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "real touches reach UIKit") }
        guard ProcessInfo.processInfo.environment["EXACT_TOUCH_PORT"] != nil else {
            throw missing("touch", "injected pinches reach UIPinchGestureRecognizer and UIScrollView")
        }
        let touch = try TouchRunner(self)
        let (window, p, scroll, events, clear) = try hostedPinchSurface(scene, touch: touch)
        defer {
            touch.connection.cancel()
            window.isHidden = true
            window.rootViewController = nil
            window.windowScene = nil
            withExtendedLifetime(p) {}
        }
        let cx = window.bounds.midX, cy = window.bounds.midY
        let display = [Double(window.screen.bounds.width), Double(window.screen.bounds.height)]

        // 1. Spread: span 100 -> 200 (~2x) reports pinch + one pinchrelease at pair midpoint, no post-pinch fling.
        XCTAssertEqual(try touch.ask([
            "op": "pinch",
            "screen": [try fixed(CGPoint(x: cx - 50, y: cy), in: window), try fixed(CGPoint(x: cx + 50, y: cy), in: window)],
            "screenTo": [try fixed(CGPoint(x: cx - 100, y: cy), in: window), try fixed(CGPoint(x: cx + 100, y: cy), in: window)],
            "over": 0.25, "display": display,
        ])["done"] as? Bool, true)
        waitFor("spread pinchrelease arrives", cap: 5) { events().contains { $0.0 == 68 } }
        let spreadMoves = events().filter { $0.0 == 67 }
        let spreadReleases = events().filter { $0.0 == 68 }
        XCTAssertGreaterThan(spreadMoves.count, 0)
        XCTAssertEqual(spreadReleases.count, 1)
        let spread = try XCTUnwrap(spreadReleases.first)
        XCTAssertEqual(spread.1, 2.0, accuracy: 0.15)
        XCTAssertEqual(spread.2, Double(cx), accuracy: 15)
        XCTAssertEqual(spread.3, Double(cy), accuracy: 15)
        let offsetAfterSpread = scroll.contentOffset.y
        RunLoop.main.run(until: Date().addingTimeInterval(0.25))
        XCTAssertFalse(scroll.isDecelerating, "pinch end must not start a scroll fling")
        XCTAssertEqual(scroll.contentOffset.y, offsetAfterSpread, accuracy: 2.0)

        // 2. Squeeze: span 200 -> 100 (~0.5x) reports one pinchrelease at ~0.5x.
        clear()
        XCTAssertEqual(try touch.ask([
            "op": "pinch",
            "screen": [try fixed(CGPoint(x: cx - 100, y: cy), in: window), try fixed(CGPoint(x: cx + 100, y: cy), in: window)],
            "screenTo": [try fixed(CGPoint(x: cx - 50, y: cy), in: window), try fixed(CGPoint(x: cx + 50, y: cy), in: window)],
            "over": 0.25, "display": display,
        ])["done"] as? Bool, true)
        waitFor("squeeze pinchrelease arrives", cap: 5) { events().contains { $0.0 == 68 } }
        let squeezeReleases = events().filter { $0.0 == 68 }
        XCTAssertEqual(squeezeReleases.count, 1)
        XCTAssertEqual(try XCTUnwrap(squeezeReleases.first).1, 0.5, accuracy: 0.1)

        // 3. One-finger vertical drag still scrolls cleanly with zero pinch reports.
        clear()
        scroll.setContentOffset(CGPoint(x: 0, y: 600), animated: false)
        let beforeScroll = scroll.contentOffset.y
        var drag = try TouchRunner.aim(CGPoint(x: cx, y: cy + 120), in: window)
        let end = try TouchRunner.aim(CGPoint(x: cx, y: cy - 120), in: window)
        drag.merge(["op": "drag", "to": end["point"]!, "screenTo": end["screen"]!, "velocity": 800, "press": 0.02, "hold": 0.0]) { _, new in new }
        XCTAssertEqual(try touch.ask(drag)["done"] as? Bool, true)
        RunLoop.main.run(until: Date().addingTimeInterval(0.2))
        XCTAssertGreaterThan(scroll.contentOffset.y, beforeScroll + 80)
        XCTAssertTrue(events().isEmpty)
    }

    /// A child bound to `pinch` in the first finger's touchdown, where the second lands later: UIKit gives a
    /// recognizer added during a touch only the touches that begin after it, so the parent, which holds both,
    /// reports the pinch and its one release, and the child nothing. The next pinch is the child's alone.
    func testHostedPinchBoundOnFirstTouchReportsFromTheChildOnTheNextPinch() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "real touches reach UIKit") }
        guard ProcessInfo.processInfo.environment["EXACT_TOUCH_PORT"] != nil else {
            throw missing("touch", "injected fingers begin on either side of a listener change")
        }
        let touch = try TouchRunner(self)
        let (window, p, _, _, _) = try hostedPinchSurface(scene, touch: touch)
        defer { withExtendedLifetime(p) {} }
        let child = try XCTUnwrap(p.views[3])
        let cx = window.bounds.midX, cy = window.bounds.midY
        child.handlers = ["pointerdown"]
        p.onPointer = { id, kind, sample in
            guard id == child.id, kind == .down, abs(sample.clientX - Double(cx - 50)) <= 10,
                  !child.handlers.contains("pinch") else { return }
            child.handlers = ["pointerdown", "pinch", "pinchrelease"]
        }

        var events: [(node: UInt32, kind: UInt32, scale: Double)] = []
        var childIdleAtFirstPinch: Bool?
        p.onClipboard = { id, kind, payload in
            guard kind == 67 || kind == 68 else { return }
            guard let scale = payload.split(separator: ",", omittingEmptySubsequences: false).first.flatMap({ Double($0) }) else {
                XCTFail("Missing scale in pinch payload: \(payload)")
                return
            }
            if id == 2, kind == 67, !events.contains(where: { $0.node == 2 && $0.kind == 67 }) {
                childIdleAtFirstPinch = child.extras?.reportingPinch?.idle
            }
            events.append((id, kind, scale))
        }

        let display = [window.screen.bounds.width, window.screen.bounds.height]
        let screen = try [cx - 50, cx + 50].map { try fixed(CGPoint(x: $0, y: cy), in: window) }
        let screenTo = try [cx - 100, cx + 100].map { try fixed(CGPoint(x: $0, y: cy), in: window) }
        let legs: [[String: Any]] = screenTo.map { ["to": $0, "over": 0.25, "hold": 0.05] }
        let fingers: [[String: Any]] = [
            ["screen": screen[0], "press": 0.8, "path": [legs[0]]],
            ["screen": screen[1], "down": 0.5, "press": 0.3, "path": [legs[1]]],
        ]
        XCTAssertEqual(try touch.ask(["op": "fingers", "fingers": fingers, "display": display])["done"] as? Bool, true)
        waitFor("the parent reports pinchrelease", facts: { "\(events)" }) {
            events.contains { $0.node == 2 && $0.kind == 68 }
        }
        waitForMainQueue()
        XCTAssertTrue(events.contains { $0.node == 2 && $0.kind == 67 }, "\(events)")
        XCTAssertTrue(events.allSatisfy { $0.node == 2 }, "\(events)")
        XCTAssertEqual(childIdleAtFirstPinch, false, "\(events)")
        let releases = events.filter { $0.node == 2 && $0.kind == 68 }
        XCTAssertEqual(releases.count, 1, "\(events)")
        XCTAssertEqual(try XCTUnwrap(releases.first, "\(events)").scale, 2.0, accuracy: 0.15, "\(events)")

        events.removeAll()
        XCTAssertEqual(try touch.ask([
            "op": "pinch", "screen": screen, "screenTo": screenTo, "over": 0.25, "display": display,
        ])["done"] as? Bool, true)
        waitFor("the child reports pinchrelease", facts: { "\(events)" }) {
            events.contains { $0.node == child.id && $0.kind == 68 }
        }
        waitForMainQueue()
        XCTAssertTrue(events.allSatisfy { $0.node == child.id }, "\(events)")
        XCTAssertTrue(events.contains { $0.kind == 67 }, "\(events)")
        let childReleases = events.filter { $0.kind == 68 }
        XCTAssertEqual(childReleases.count, 1, "\(events)")
        XCTAssertEqual(try XCTUnwrap(childReleases.first, "\(events)").scale, 2.0, accuracy: 0.15, "\(events)")
    }

    func testSwipeDisplacementClampsOneSidedExcess() {
        let m = SwipeDisplacement(base: 0)
        let (own, excess) = m.clamped(-45, right: true, left: false)
        XCTAssertEqual(own, 0, accuracy: 1e-9)
        XCTAssertEqual(excess, -45, accuracy: 1e-9)
        let (ownLeft, excessLeft) = m.clamped(30, right: false, left: true)
        XCTAssertEqual(ownLeft, 0, accuracy: 1e-9)
        XCTAssertEqual(excessLeft, 30, accuracy: 1e-9)
        let (ownRight, excessRight) = m.clamped(40, right: true, left: false)
        XCTAssertEqual(ownRight, 40, accuracy: 1e-9)
        XCTAssertEqual(excessRight, 0, accuracy: 1e-9)
    }

    /// A swipe that ends with its excess handed to the pan around it (`handleSwipe`) releases that pan with the
    /// finger's velocity and lets go of it.
    func testASwipeHandedToItsListsPanReleasesThatPanWithTheFingersVelocity() throws {
        let p = Presenter()
        window = UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 400))
        p.viewport.frame = window.bounds
        window.addSubview(p.viewport)
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "handlers": ["pan", "panrelease"], "style": ["touch_action": "pan-left pan-y"]],
            ["op": "create", "id": 2, "kind": "view", "handlers": ["swiperight"], "style": ["touch_action": "pan-y"]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 360.0, "h": 300.0],
            ["op": "frame", "id": 2, "x": 40.0, "y": 40.0, "w": 200.0, "h": 60.0],
        ]))
        window.makeKeyAndVisible()
        let child = try XCTUnwrap(p.views[2])
        var log: [String] = []
        p.onPan = { id, dx, dy in log.append("pan \(id) \(dx) \(dy)") }
        p.onPanRelease = { id, vx, vy in log.append("release \(id) \(vx) \(vy)") }
        // The swipe right came back 35 points past rest, which the list's pan took
        let pan = Pan()
        pan.speed = CGPoint(x: -420, y: 0)
        child.swipeHandoffTarget = p.views[1]
        child.swipeHandoffX = -35
        pan.phase = .ended; pan.moved = CGPoint(x: -35, y: 0)
        child.handleSwipe(pan)
        XCTAssertEqual(log, ["release 1 -420.0 0.0"])
        XCTAssertNil(child.swipeHandoffTarget)
        XCTAssertEqual(child.swipeHandoffX, 0)
    }

    /// Synthetic `tap … drag` matches UIKit's pan admission: a drag mostly along an axis a scroller
    /// hides or has no range on moves nothing (`scrolledBy: [0, 0]`), while an along-axis drag scrolls.
    func testSyntheticScrollDragRefusesOffAxisAndNoRangeDrags() throws {
        let session = ExactApp.shared.makeSession(label: "synthetic-drag-admit-\(UUID().uuidString)")
        defer { session.destroy() }
        let p = session.presenter
        window = UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 400))
        window.rootViewController = UIViewController()
        p.viewport.frame = window.bounds
        window.rootViewController?.view.addSubview(p.viewport)
        window.makeKeyAndVisible()
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "style": ["overflow_x": "hidden", "overflow_y": "auto"]],
            ["op": "create", "id": 2, "kind": "view"],
            ["op": "create", "id": 3, "kind": "view", "style": ["overflow_x": "auto", "overflow_y": "auto"]],
            ["op": "create", "id": 4, "kind": "view"],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "children", "id": 3, "ids": [4]],
            ["op": "roots", "ids": [1, 3]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 200.0, "h": 200.0],
            ["op": "content", "id": 1, "w": 200.0, "h": 800.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 200.0, "h": 800.0],
            ["op": "frame", "id": 3, "x": 200.0, "y": 0.0, "w": 200.0, "h": 200.0],
            ["op": "content", "id": 3, "w": 200.0, "h": 800.0],
            ["op": "frame", "id": 4, "x": 0.0, "y": 0.0, "w": 200.0, "h": 800.0],
        ]))
        let vertical = try XCTUnwrap(p.views[1]?.scroll)
        let twoAxis = try XCTUnwrap(p.views[3]?.scroll)
        let agent = Agent(session: session)

        // Mostly horizontal (-150, -60) on overflow-y: auto moves nothing (hidden x axis).
        var reply = agent.tap(["id": 1, "scrollDrag": [-150.0, -60.0], "ms": 0.0])
        XCTAssertNil(reply["error"], "\(reply)")
        XCTAssertEqual(reply["scrolledBy"] as? [Double], [0.0, 0.0])
        XCTAssertEqual(vertical.contentOffset.y, 0, accuracy: 0.5)

        // Mostly horizontal (-150, -60) on overflow: auto with zero horizontal range also moves nothing.
        reply = agent.tap(["id": 3, "scrollDrag": [-150.0, -60.0], "ms": 0.0])
        XCTAssertNil(reply["error"], "\(reply)")
        XCTAssertEqual(reply["scrolledBy"] as? [Double], [0.0, 0.0])
        XCTAssertEqual(twoAxis.contentOffset.y, 0, accuracy: 0.5)

        // Mostly vertical (-40, -150) scrolls vertically as expected.
        reply = agent.tap(["id": 1, "scrollDrag": [-40.0, -150.0], "ms": 0.0])
        XCTAssertNil(reply["error"], "\(reply)")
        let moved = try XCTUnwrap(reply["scrolledBy"] as? [Double])
        XCTAssertEqual(moved[0], 0, accuracy: 0.5)
        XCTAssertGreaterThan(moved[1], 100)
        XCTAssertGreaterThan(vertical.contentOffset.y, 100)
    }

}
#endif
