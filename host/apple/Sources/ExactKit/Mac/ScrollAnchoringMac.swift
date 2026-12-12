// A scroll container's place across a batch on AppKit: a `scrollFollowEnd`
// container at its end stays there (LLP 1001); anywhere else above the start,
// CSS scroll anchoring keeps the visible content still (`ScrollAnchoring`).
// The presenter calls `captureScrollPosition` before a batch and
// `restoreScrollPosition` after its layout; an explicit `scrollTop` then wins.
#if os(macOS)
import AppKit

extension NodeView {
    func captureScrollPosition(focused: @autoclosure () -> NodeView?) {
        beforeLayoutScroll = scroll.map {
            let r = $0.scrollRange
            return CGPoint(x: $0.contentView.bounds.minX - $0.contentShift.x - r.minX,
                           y: $0.contentView.bounds.minY - $0.contentShift.y - r.minY)
        }
        followedScroll = nil
        scrollAnchor = nil
        // A hidden (`display: none`) follower is left to `hiddenScroll`, which
        // puts its offset back when the box returns.
        guard let sv = scroll, let doc = sv.documentView, hasLayoutBox else { return }
        let top = sv.contentView.bounds.minY, r = sv.scrollRange
        if props["scrollFollowEnd"] == "true" {
            followedScroll = (top, top >= r.maxY - 1)
            if top >= r.maxY - 1 { return }
        }
        // No anchor at the scroll origin (spec §2.2): content inserted there shows.
        guard presenter?.blocks.suppressesScrollAnchoring(for: self) != true else { return }
        let half = sv.scrollReadBackHalfPixel
        guard sv.contentShift.y > 0 ? top - sv.contentShift.y < r.minY - 0.5 : top > r.minY + half else { return }
        scrollAnchor = ScrollAnchoring.anchor(in: self, space: doc, port: doc.convert(sv.visibleScrollport, from: sv.contentView), focused: focused())
    }

    /// `authored`: the batch asks for a scroll of it (a `scrollIntoView` of
    /// something in it, which comes after the batch, or a `scrollTop` write).
    func restoreScrollPosition(authored: Bool = false) {
        defer { followedScroll = nil; scrollAnchor = nil }
        guard let sv = scroll, let doc = sv.documentView else { return }
        let r = sv.scrollRange
        let live = sv.scrollsItself
        let half = sv.scrollReadBackHalfPixel
        var y: CGFloat
        if props["scrollFollowEnd"] == "true", followedScroll?.end ?? true {
            // The app's scroll owns the offset until it settles: one the batch
            // asks for, a reveal or a smooth `scrollTop` write under way. The
            // end is not followed meanwhile, `scrollFollowEnd` turning true
            // included, and after only where it rests at the end (LLP 1070.000 §15).
            if authored || scrollEnd?.elementAnimation != nil { return }
            // Leave offset to AppKit during a live trackpad scroll or rubber band
            if live || sv.contentView.bounds.minY > r.maxY + 0.5 { return }
            y = r.maxY
        } else {
            let at = sv.contentView.bounds.minY
            let top = followedScroll?.top ?? beforeLayoutScroll.map { $0.y + sv.contentShift.y + r.minY } ?? at
            let shift = scrollAnchor.flatMap { anchor in
                #if DEBUG
                assert(presenter?.blocks.suppressesScrollAnchoring(for: self) != true,
                       "scrollAnchor must not shift scroll position during a band-only owner update")
                #endif
                return ScrollAnchoring.shift(of: anchor, in: self, space: doc, changes: presenter?.anchorChanges ?? .init(),
                                             live: { [weak self] in self?.presenter?.views[$0.id] === $0 })
            }
            if live {
                // Shift directly without clamping during a live scroll or rubber band only when an anchor moved
                guard let shift, abs(shift) > half else { return }
                y = at + shift
            } else {
                // A plain scroller is written only when its anchor moved: never in
                // the middle of a rubber band or a smooth scroll it has no reason
                // to touch. Without an anchor it keeps its numeric offset, as
                // AppKit left it; a followed one restores only when in range and displaced.
                let moved = abs(shift ?? 0) > half
                let restoreFollowed = followedScroll != nil && at >= r.minY - 0.5 && at <= r.maxY + 0.5 && abs(at - top) > half
                guard moved || restoreFollowed else { return }
                y = ScrollAnchoring.adjusted(top: top, before: 0, after: shift ?? 0, minimum: r.minY, maximum: r.maxY)
            }
        }
        if abs(sv.contentView.bounds.minY - y) > half {
            sv.contentView.scroll(to: NSPoint(x: sv.contentView.bounds.minX, y: y))
            sv.reflectScrolledClipView(sv.contentView)
        }
    }
}
#endif
