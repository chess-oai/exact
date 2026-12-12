// CSS scroll anchoring on a plain UIKit scroller (`ScrollAnchoring.swift`,
// #138 X23d). A `scrollFollowEnd` scroller keeps its own reading anchor
// (`NodeViewIOS.captureScrollPosition`); every other one takes the spec's.
#if os(iOS) || os(tvOS)
import UIKit

extension ScrollAnchoring.Changes {
    /// Transforms arrive as presentation ops, outside the style dictionary.
    /// UIKit includes them in converted bounds, so the spec's transform
    /// suppression must be recorded before the view's value changes.
    mutating func notePresentation(_ op: BatchOp, on view: NodeView) {
        let changed: Bool
        switch op.property {
        case "translate":
            changed = view.translatePx != CGPoint(x: op.x, y: op.y)
                || view.translatePercent != CGPoint(x: op.w, y: op.h)
        case "scale": changed = view.scale != CGPoint(x: op.x, y: op.y)
        case "rotate": changed = view.rotate != CGFloat(op.x) || view.rotationAxis != [op.y, op.w, op.h]
        default: return
        }
        if changed { layout.insert(view.id) }
    }
}

extension NodeView {
    /// Whether `sv` sits away from its block-axis scroll origin. The spec takes no anchor at the origin (§2.2):
    /// content inserted there shows.
    func awayFromScrollOrigin(_ sv: UIScrollView) -> Bool {
        let shiftY = (sv as? ScrollView)?.contentShift.y ?? 0
        return shiftY > 0 ? sv.contentOffset.y + scrollTopInset(sv) < -0.5 : sv.contentOffset.y > -sv.adjustedContentInset.top
    }

    func captureScrollAnchor(_ sv: UIScrollView, focused: NodeView?) {
        guard hasLayoutBox, awayFromScrollOrigin(sv) else { return }
        // The scrollport: what a bar or the safe area covers is not in view.
        // The children are in its content view, whose coordinates are the scroll view's content's (`ScrollContent`)
        let i = sv.adjustedContentInset, space = (sv as? ScrollView)?.content ?? sv
        let port = sv.convert(sv.bounds.inset(by: UIEdgeInsets(top: i.top, left: 0, bottom: i.bottom, right: 0)), to: space)
        scrollAnchor = ScrollAnchoring.anchor(in: self, space: space, port: port, focused: focused)
    }

    func restoreScrollAnchor(_ sv: UIScrollView) {
        guard let anchor = scrollAnchor,
              let shift = ScrollAnchoring.shift(of: anchor, in: self, space: (sv as? ScrollView)?.content ?? sv, changes: presenter?.anchorChanges ?? .init(),
                                                live: { [weak self] in self?.presenter?.views[$0.id] === $0 }),
              shift != 0 else { return }
        #if DEBUG
        assert(presenter?.owners.suppressesScrollAnchoring(for: self) != true,
               "restoreScrollAnchor must not shift contentOffset during a band-only owner update")
        #endif
        // An element reveal heads for where its target now is instead (`IntoView.swift`).
        if presenter?.elementScrolls.revealing(sv) != nil { presenter?.elementScrolls.retarget(sv); return }
        // A smooth `scrollTop` write runs on to its target without anchoring shifting it away.
        if authoredScrollAnimating { return }
        // Shift directly without quantizing or clamping while a finger, fling, or UIKit scroll animation moves the port
        if sv.scrollsItself {
            let target = CGPoint(x: sv.contentOffset.x, y: sv.contentOffset.y + shift)
            if !PixelGrid.same(sv.contentOffset, target, in: sv) {
                ScrollView.writingOffset { sv.contentOffset = target }
            }
            return
        }
        let i = sv.adjustedContentInset
        // From the current offset, as Chromium adjusts it: UIKit does not clamp
        // on a content size change, and a collapsing title may have moved it.
        let y = ScrollAnchoring.adjusted(top: sv.contentOffset.y, before: 0, after: shift, minimum: -i.top,
                                         maximum: sv.contentSize.height + i.bottom - sv.bounds.height)
        let target = PixelGrid.offset(CGPoint(x: sv.contentOffset.x, y: y), in: sv)
        if !PixelGrid.same(sv.contentOffset, target, in: sv) { sv.setContentOffset(target, animated: false) }
    }
}
#endif
