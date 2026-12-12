import ExactKit
import CExact
#if os(iOS) || os(tvOS)
import UIKit
import QuartzCore

extension NodeView {
    func transformDragModel() -> TransformDragPosition? {
        guard scale.x == scale.y, style["transform"] == nil else { return nil }
        return TransformDragPosition(x: Double(translate.x), y: Double(translate.y), scale: Double(scale.x))
    }
    func transformDragPresentation() -> TransformDragPosition? {
        guard rotate == 0, contextTransform.isIdentity, style["transform"] == nil else { return nil }
        // UIView applies its anchor separately; this matrix already excludes
        // the center translation unlike the AppKit layer mapping.
        // The render tree's copy only while Core Animation runs a curve on it.
        let source = layer.animationKeys()?.isEmpty == false ? layer.presentation() ?? layer : layer
        return TransformDragPosition(matrix: source.affineTransform(), center: .zero)
    }
    func updateTransformDragGesture() {
        // tvOS has no multi-finger pan or pinch.
        #if !os(tvOS)
        if let binding = presenter?.transformBindings[id], binding.target != nil {
            if transformRecognizer == nil {
                let pan = TimedPan(target: self, action: #selector(transformDragging(_:)))
                pan.maximumNumberOfTouches = binding.axis == .both ? 2 : 1; pan.delegate = self
                let pinch = TimedPinch(target: self, action: #selector(transformDragging(_:)))
                pinch.delegate = self
                addGestureRecognizer(pan); addGestureRecognizer(pinch)
                transformRecognizer = pan; contact = TransformContact(pinch)
                hostTransformGestures()
            } else {
                transformRecognizer?.maximumNumberOfTouches = binding.axis == .both ? 2 : 1
            }
        } else if presenter?.transformBindings[id]?.target == nil, transformRecognizer != nil {
            let previous = transformHold; transformHold = nil
            DispatchQueue.main.async { previous?.cancel() }
            detachTransformGestures()
        }
        #endif
    }
    /// The binding's recognizers: eligible handles only, and the pinch only
    /// where the binding is unconfined (`axis == .both`) and the platform
    /// would not zoom — a node from here up whose `touch-action` excludes
    /// `pinch-zoom`, as the browser decides (§2). On 1-axis confined drags,
    /// perpendicular pans reject before recognition so perpendicular scrollers
    /// and edge back-swipe work. On unconfined drags, the pan leaves the
    /// platform an axis the handle's own `touch-action` names when a scroller
    /// would take it (rule 2: `pan-x` on a pager's photo pages it sideways),
    /// as a browser cancels the pointer; `auto` and `manipulation` keep every
    /// drag the binding's, and a pan joining the binding's pinch is always
    /// admitted (rule 6).
    func transformShouldBegin(_ gesture: UIGestureRecognizer) -> Bool? {
        guard gesture === transformRecognizer || gesture === contact?.pinch else { return nil }
        guard SwipeInput.allows(self), let binding = presenter?.transformBindings[id], binding.target != nil else { return false }
        guard gesture === transformRecognizer else { return binding.axis == .both && !allowsPinchZoom }
        guard let pan = gesture as? UIPanGestureRecognizer else { return true }
        let velocity = pan.velocity(in: self), translation = pan.translation(in: self)
        let direction = velocity == .zero ? translation : velocity
        if binding.axis != .both, direction != .zero {
            let horizontal = abs(direction.x) > abs(direction.y)
            if (binding.axis == .x && !horizontal) || (binding.axis == .y && horizontal) { return false }
        }
        let action = style["touch_action"]?.string ?? "auto"
        guard action != "auto", action != "manipulation" else { return true }
        if binding.axis == .both, let pinch = contact?.pinch, pinch.state == .began || pinch.state == .changed { return true }
        guard direction != .zero else { return true }
        // UIKit's translation for a touch starts where it recognized the pan,
        // about ten points past where the finger landed, which can be over a
        // scroller the touch never reached. One finger's drag began where it
        // landed.
        let location = pan.location(in: self)
        let start = contact?.panDown.map { convert($0, from: nil) } ?? CGPoint(x: location.x - translation.x, y: location.y - translation.y)
        return !platformPans(direction, from: start)
    }
    /// Whether the platform takes a drag in `direction` begun at `start`
    /// (this view's points): `touch-action` intersected from the node hit
    /// there up through the scroller that would move — the nearest enabled
    /// one that can on that axis (its insets count), or past one at its edge to the
    /// scroller it chains to — its owner included, as CSS and
    /// `ScrollView.gestureRecognizerShouldBegin` decide. With no such
    /// scroller nothing would take it.
    func platformPans(_ direction: CGPoint, from start: CGPoint) -> Bool {
        let horizontal = abs(direction.x) > abs(direction.y)
        var view: UIView? = hitTest(start, with: nil) ?? self
        while let current = view {
            if let scroll = current as? UIScrollView, scroll is ScrollView || scroll is GroupedScroller {
                let i = scroll.adjustedContentInset
                let room = horizontal ? scroll.contentSize.width + i.left + i.right - scroll.bounds.width
                                      : scroll.contentSize.height + i.top + i.bottom - scroll.bounds.height
                if scroll.isScrollEnabled, (horizontal ? (scroll as? ScrollView)?.scrollsX ?? false : (scroll as? ScrollView)?.scrollsY ?? (scroll.superview as? NodeView)?.scrollsVertically ?? false) && room > 0.5 {
                    if let owner = scroll.superview as? NodeView, !owner.allowsTouchPan(direction) { return false }
                    if (scroll as? ScrollView)?.chains(direction) != true { return true }
                }
            } else if let node = current as? NodeView, !node.allowsTouchPan(direction) {
                return false
            }
            view = current.superview
        }
        return false
    }
    var allowsPinchZoom: Bool {
        var view: UIView? = self
        while let current = view {
            if let node = current as? NodeView {
                let action = node.style["touch_action"]?.string ?? "auto"
                if !(action == "auto" || action == "manipulation" || action.split(separator: " ").contains("pinch-zoom")) { return false }
            }
            view = current.superview
        }
        return true
    }
    @objc(gestureRecognizer:shouldRecognizeSimultaneouslyWithGestureRecognizer:)
    package func gestureRecognizer(_ gesture: UIGestureRecognizer, shouldRecognizeSimultaneouslyWith other: UIGestureRecognizer) -> Bool {
        guard presenter?.transformBindings[id]?.axis == .both else { return false }
        let pair: [UIGestureRecognizer?] = [transformRecognizer, contact?.pinch]
        return pair.contains { $0 === gesture } && pair.contains { $0 === other }
    }
    /// The clip's centre in window points: the origin of the focal arithmetic.
    private var transformCenter: CGPoint? {
        guard let clipID = presenter?.transformBindings[id]?.clip, let clip = presenter?.views[clipID], let window else { return nil }
        return clip.convert(CGPoint(x: clip.bounds.midX, y: clip.bounds.midY), to: window)
    }
    #if !os(tvOS)
    @objc func transformDragging(_ gesture: UIGestureRecognizer) {
        guard let contact = contact, let pan = transformRecognizer else { return }
        let time = (gesture as? TimedGesture)?.time(gesture.state) ?? CACurrentMediaTime(), isPan = gesture === pan
        func focal() -> CGPoint { (contact.panning ? pan : contact.pinch).location(in: window) }
        func anchor(_ from: CGPoint? = nil) {
            guard let hold = transformHold as? TransformDragHold, let value = TransformDragPosition(hold.current) else { return }
            contact.anchor = (value, from ?? focal(), contact.pinch.scale, gesture.numberOfTouches)
        }
        func current() -> [Double]? {
            guard let anchor = contact.anchor, let center = transformCenter else { return nil }
            let from = anchor.focal, to = focal()
            let factor = contact.pinching ? Double(contact.pinch.scale / anchor.scale) : 1
            return anchor.value.focused(from: CGPoint(x: from.x - center.x, y: from.y - center.y),
                                        to: CGPoint(x: to.x - center.x, y: to.y - center.y), factor: factor)?.values
        }
        switch gesture.state {
        case .began:
            // A touch's pan translation starts where UIKit recognized it, past
            // its hysteresis. When one finger's pan begins the hold, the hold
            // starts where and when that finger touched down and steps to it
            // in its first sample, so the target is under the finger and the
            // release's velocity counts the travel at the finger's pace.
            // Otherwise the pan keeps the movement that recognized it (a
            // coalesced drag may begin and end at once).
            let point = pan.location(in: window)
            let down = isPan && !contact.pinching && transformHold == nil ? contact.panDown : nil
            if transformHold == nil {
                let travel = down.map { CGPoint(x: point.x - $0.x, y: point.y - $0.y) } ?? .zero
                transformHold = TransformDragHold(self, time: time, travel: travel,
                                                  down: down == nil ? nil : (pan as? TimedPan)?.down?.time)
            }
            guard transformHold != nil else { return }
            if isPan { contact.panning = true } else { contact.pinching = true }
            let t = pan.translation(in: window)
            anchor(isPan && !contact.pinching ? (down == nil ? CGPoint(x: point.x - t.x, y: point.y - t.y) : point) : nil)
            if let values = current(), (transformHold as? TransformDragHold)?.move(to: values, time: time) != true { transformHold?.cancel(); transformHold = nil }
        case .changed:
            guard let hold = transformHold as? TransformDragHold else { return }
            if contact.anchor?.touches != gesture.numberOfTouches, isPan || !contact.panning { anchor() }
            guard let values = current(), hold.move(to: values, time: time) else {
                hold.cancel(); transformHold = nil; contact.panning = false; contact.pinching = false; return
            }
        case .ended, .cancelled, .failed:
            if isPan { contact.panning = false } else { contact.pinching = false }
            guard let hold = transformHold as? TransformDragHold else { return }
            if contact.panning || contact.pinching { anchor(); return }
            // The last of the pair ends: one release while both tokens are live.
            transformHold = nil
            hold.finish(to: nil, time: time, cancel: gesture.state != .ended)
        default: break
        }
    }
    #endif
}
#endif
