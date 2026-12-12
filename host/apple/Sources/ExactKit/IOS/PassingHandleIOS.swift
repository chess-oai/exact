// A drag handle with no press of its own takes a touch only once it moves,
// as react-native-drawer-layout's edge pan and UIKit's screen-edge pan do: a
// tap in its frame reaches what is under it. The handle is never the hit
// view; its pan and pinch watch from the window for touches that begin where
// the handle would have been hit, and the other recognizers there wait for
// the pan to fail, so a drag still goes to the handle first and cancels the
// touches below once it begins.
#if os(iOS)
import UIKit

extension NodeView {
    /// The handlers that make a node the target of a tap or of a touch's
    /// whole course: a handle with any of them keeps the hit. Its
    /// `pointerdown` alone it hears from the window (`passingReceive`).
    private static let tapHandlers: Set<String> = ["press", "dblclick", "contextmenu", "pointerup", "pointercancel", "pointermove"]
    /// A transform drag's handle that a tap passes through.
    package var passesTaps: Bool {
        transformRecognizer != nil && kind != "button" && field == nil && textArea == nil && handlers.isDisjoint(with: Self.tapHandlers)
    }
    /// The handle a hit test is asked for as if it took touches itself.
    private static weak var probing: NodeView?
    /// Whether `hitTest` lets a touch pass through this handle.
    package var passesHit: Bool { passesTaps && Self.probing !== self }
    /// Whether a touch at `point` (window points) would hit this handle as
    /// itself: nothing above it there, it shown and taking touches.
    func wouldTake(at point: CGPoint) -> Bool {
        guard let window else { return false }
        Self.probing = self
        defer { Self.probing = nil }
        return window.hitTest(point, with: nil) === self
    }
    /// Whether a touch that begins in this passing handle sends it `pointerdown`.
    var hearsPassingDown: Bool { handlers.contains("pointerdown") && !disabled && !inert }
    private var transformGestures: [UIGestureRecognizer] { [transformRecognizer, transformContact?.pinchRecognizer].compactMap { $0 } }
    /// The transform drag's pan and pinch on the window for a passing
    /// handle, else on the handle itself.
    package func hostTransformGestures() {
        guard transformRecognizer != nil || transformContact?.pinchRecognizer != nil else { return }
        let host: UIView = passesTaps ? window ?? self : self
        for g in transformGestures where g.view !== host {
            g.view?.removeGestureRecognizer(g)
            host.addGestureRecognizer(g)
        }
    }
    /// Detach the transform drag's pan and pinch from whichever view (handle
    /// or window) currently hosts them.
    package func detachTransformGestures() {
        for g in transformGestures { g.view?.removeGestureRecognizer(g) }
        transformRecognizer = nil
        transformContact = nil
        passingTouch = nil
        passingEvent = nil
    }
    /// Keep the event UIKit offers before `shouldReceive(_:touch:)` so `isPrimary` reads all active touches.
    @objc(gestureRecognizer:shouldReceiveEvent:)
    package func gestureRecognizer(_ gestureRecognizer: UIGestureRecognizer, shouldReceive event: UIEvent) -> Bool {
        if gestureRecognizer === transformRecognizer { passingEvent = event }
        return true
    }
    /// `shouldReceive` for a passing handle's pan or pinch, nil for any other recognizer.
    func passingReceive(_ gesture: UIGestureRecognizer, _ touch: UITouch) -> Bool? {
        guard gesture.view !== self, transformGestures.contains(where: { $0 === gesture }) else { return nil }
        guard wouldTake(at: touch.location(in: window)) else { return false }
        guard gesture === transformRecognizer else { return true }
        passingTouch = touch
        transformContact?.panReceived(touch, at: touch.location(in: window))
        if hearsPassingDown {
            let point = touch.location(in: self), box = contentBox(), client = presenter?.client(touch.location(in: nil)) ?? .zero
            let isPrimary = touch.isPrimary(in: passingEvent?.allTouches?.contains(touch) == true ? passingEvent : nil)
            presenter?.pointer(id, .down, PointerSample(x: Double(point.x - box.minX), y: Double(point.y - box.minY), buttons: 1, pressure: 0.5,
                                                        type: "touch", id: 2, clientX: Double(client.x), clientY: Double(client.y), isPrimary: isPrimary))
        }
        return true
    }
    /// What is under a passing handle waits for its pan while a touch that
    /// began in the handle is down.
    func passingRequiresFailure(of gesture: UIGestureRecognizer, by other: UIGestureRecognizer) -> Bool {
        guard gesture === transformRecognizer, gesture.view !== self, !transformGestures.contains(where: { $0 === other }),
              let touch = passingTouch, touch.phase != .ended, touch.phase != .cancelled else { return false }
        return true
    }
}

#if EXACT_AGENT
extension NodeView {
    /// Whether a touch at `point` (window points) begins in this passing
    /// handle, the hit view being what is under it. A raw-input canvas's
    /// touch reaches no handle (`gestureRecognizer(_:shouldReceive:)`).
    func passingTakes(at point: CGPoint) -> Bool {
        passesTaps && wouldTake(at: point) && !CanvasInputs.owns(window?.hitTest(point, with: nil))
    }
}

extension Presenter {
    /// The passing handles in `window` that a touch at `point` (its points) begins in.
    func passingHandles(at point: CGPoint, in window: UIWindow?) -> [NodeView] {
        guard let window else { return [] }
        return drags.transformHandles.compactMap { views[$0] }.filter { $0.window === window && $0.passingTakes(at: point) }
    }
}
#endif
#elseif os(tvOS)
import UIKit

extension NodeView {
    package var passesHit: Bool { false }
    package func hostTransformGestures() {}
    package func detachTransformGestures() {}
    func passingReceive(_ gesture: UIGestureRecognizer, _ touch: UITouch) -> Bool? { nil }
}

#if EXACT_AGENT
extension Presenter {
    func passingHandles(at point: CGPoint, in window: UIWindow?) -> [NodeView] { [] }
}
#endif
#endif
