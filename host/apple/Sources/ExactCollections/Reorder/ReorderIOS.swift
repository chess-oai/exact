// Arrange on UIKit: UIKit recognizes. A handle starts on the drag itself
// where touch-action keeps the platform's pan off the contact's direction:
// on either axis for a grouped grip, whose ghost moves freely (LLP 1094 D6),
// and vertically for another. A mouse's drag starts at once, as on the web.
// Any handle starts on a long press, which a scroller's pan beats by moving
// first (scroll always wins). A row menu's interaction (`contextPopover`)
// takes that press instead, and once its menu shows, no recognizer here
// receives the touch: UIKit hands a held menu on to a drag only for a
// `UIDragInteraction`, so such a handle lifts by touch only on a move that
// touch-action gives it.
import ExactCore
import ExactKit
import CExact
#if os(iOS) || os(tvOS)
import UIKit
import QuartzCore

extension NodeView {
    func updateReorderGesture() {
        let handle = !(props["reorderFor"] ?? "").isEmpty
        if handle, reorderPan == nil {
            let pan = UIPanGestureRecognizer(target: self, action: #selector(reorderDragged(_:)))
            #if !os(tvOS)
            pan.maximumNumberOfTouches = 1
            #endif
            pan.delegate = self
            let press = UILongPressGestureRecognizer(target: self, action: #selector(reorderDragged(_:)))
            press.delegate = self
            addGestureRecognizer(pan); addGestureRecognizer(press)
            reorderPan = pan; reorderPress = press
        } else if !handle, let pan = reorderPan {
            let previous = reorderHold as? ReorderHold; reorderHold = nil
            DispatchQueue.main.async { previous?.cancel() }
            removeGestureRecognizer(pan); reorderPan = nil
            if let press = reorderPress { removeGestureRecognizer(press); reorderPress = nil }
        }
    }
    /// Nil for a recognizer that is not Arrange's.
    func reorderShouldBegin(_ gesture: UIGestureRecognizer) -> Bool? {
        if gesture === reorderPress { return SwipeInput.allows(self) }
        guard gesture === reorderPan, let pan = gesture as? UIPanGestureRecognizer else { return nil }
        guard SwipeInput.allows(self) else { return false }
        let v = pan.velocity(in: window), t = pan.translation(in: window), at = pan.location(in: window)
        let start = convert(CGPoint(x: at.x - t.x, y: at.y - t.y), from: window)
        // While a drop holds (LLP 1094 D8), a grouped grip's contact is the scroller's.
        if reorderGroupList != nil {
            let group = presenter?.reorderHost?.group
            return (group == nil || group?.isLanding == true) && !platformMayPan(v == .zero ? t : v, from: start)
        }
        let vertical = HeightDragDirection.accepts(velocityX: Double(v.x), velocityY: Double(v.y),
            translationX: Double(t.x), translationY: Double(t.y))
        return vertical && !platformMayPan(CGPoint(x: 0, y: v.y == 0 ? t.y : v.y), from: start)
    }
    /// Whether touch-action leaves the contact's move in `direction`, begun
    /// at `start` (this view's points), to a scroller. Never a pointer's, which
    /// touch-action does not govern. A finger's or a pencil's as the scroller
    /// UIKit pans that way reads it (`ScrollView.admitsPan`): from the node
    /// hit at `start` now, so a move it refuses is the grip's. With no such
    /// scroller, touch-action alone decides, as on the web.
    private func platformMayPan(_ direction: CGPoint, from start: CGPoint) -> Bool {
        if reorderByPointer { return false }
        return (hitTest(start, with: nil) ?? self).touchActionAllowsPan(direction) { Self.pans($0, direction) }
    }
    /// Whether UIKit pans `scroll` for a move in `direction`: along an axis
    /// where its content has room to move or it bounces and, for a node's
    /// scroller, its style scrolls (a hidden axis keeps its room for
    /// scripts), unless it passes the move on to an enclosing scroller.
    private static func pans(_ scroll: UIScrollView, _ direction: CGPoint) -> Bool {
        guard scroll.isScrollEnabled else { return false }
        let node = scroll as? ScrollView, i = scroll.adjustedContentInset, size = scroll.contentSize, port = scroll.bounds.size
        let along = abs(direction.x) > abs(direction.y)
            ? node?.scrollsX != false && (scroll.alwaysBounceHorizontal || size.width + i.left + i.right > port.width + 0.5)
            : node?.scrollsY != false && (scroll.alwaysBounceVertical || size.height + i.top + i.bottom > port.height + 0.5)
        return along && node?.passesOn(direction) != true
    }
    @objc func reorderDragged(_ gesture: UIGestureRecognizer) {
        let point = gesture.location(in: window), time = CACurrentMediaTime()
        if reorderGroupDragged(gesture, point: point) { return }
        switch gesture.state {
        case .began:
            (reorderHold as? ReorderHold)?.cancel()
            reorderOrigin = point
            reorderHold = ReorderHold(self, point: point, time: time)
        case .changed:
            guard let hold = reorderHold as? ReorderHold else { return }
            if !hold.move(dy: Double(point.y - reorderOrigin.y), point: point, time: time) { reorderHold = nil }
        case .ended, .cancelled, .failed:
            let previous = reorderHold as? ReorderHold; reorderHold = nil
            previous?.finish(dy: Double(point.y - reorderOrigin.y), point: point, time: time, cancel: gesture.state != .ended)
        default: break
        }
    }
}

extension ReorderHold {
    /// The List's actual scrollTop (what its collection feedback reports), and
    /// where the pointer is against its port.
    func portFacts() -> (top: Double, inside: Bool, offset: Double, height: Double)? {
        guard let presenter, let node = presenter.views[state.list], let scroll = node.scroll,
              let top = presenter.collections.mainOffset(state.list) else { return nil }
        let port = scroll.bounds.inset(by: node.scrollPortInsets(scroll))
        let p = scroll.convert(point, from: nil)
        return (top, port.contains(p), Double(p.y - port.minY), Double(port.height))
    }
    /// Move the List's offset within its content; UIKit's delegate reports it.
    func scrollList(by delta: Double) -> Bool {
        guard let scroll = presenter?.views[state.list]?.scroll, scroll.scrollsY, delta.isFinite else { return false }
        let insets = scroll.adjustedContentInset
        let top = -insets.top, bottom = max(top, scroll.contentSize.height + insets.bottom - scroll.bounds.height)
        let y = min(bottom, max(top, scroll.contentOffset.y + CGFloat(delta)))
        let target = PixelGrid.offset(CGPoint(x: scroll.contentOffset.x, y: y), in: scroll)
        guard !PixelGrid.same(scroll.contentOffset, target, in: scroll) else { return false }
        ScrollView.writingOffset { scroll.setContentOffset(target, animated: false) }
        return true
    }
}
#endif
