// `scrollend` on UIKit (`ScrollEnd.swift`): the delegate reports the end of
// a drag that throws nothing, of its deceleration, and of an animation; a
// move none of them holds ends once still. A pooled view's owed end is
// dropped when it goes to another node (`NodePool`).
#if os(iOS) || os(tvOS)
import UIKit

extension NodeView {
    /// The end the reader was following moved during their interaction:
    /// settle there when it ends, as a browser's scroll anchoring does.
    package func scrollViewDidEndDragging(_ scrollView: UIScrollView, willDecelerate decelerate: Bool) {
        if !decelerate { presenter?.session?.frameHealth.endScroll(scrollView); presenter?.scrollPump.scrollEnded() }
        pagedDragEnded(scrollView)
        guard scrollView === self.scrollView else { return }
        // A follow of the end that animates ends with its animation.
        if !decelerate, !followEndIfOwed() {
            if scrollSnap?.typeChangeOwed == true { scrollDelegateEnded(scrollView) } else { endScroll() }
        }
    }
    package func scrollViewDidEndDecelerating(_ scrollView: UIScrollView) {
        presenter?.session?.frameHealth.endScroll(scrollView)
        presenter?.scrollPump.scrollEnded()
        if scrollView === self.scrollView, !followEndIfOwed() { scrollDelegateEnded(scrollView) }
    }
    package func scrollViewDidEndScrollingAnimation(_ scrollView: UIScrollView) {
        guard scrollView === self.scrollView, presenter?.elementScrolls.cutting !== scrollView,
              Self.cuttingScrollAnimation !== scrollView else { return }
        let authored = authoredScrollAnimating
        followingEndAnimated = false; authoredScrollAnimating = false
        if let after = afterScrollAnimation {
            let token = incarnation
            afterScrollAnimation = nil
            if let next = after() {
                // Capture after `after()` so bounded fallback re-arming stays valid while any external clear invalidates `gen`.
                let gen = extras?.afterScrollToken ?? 0
                // UIKit starts no new animation from inside the callback that ends one (`CollectionHost.animationEnded`):
                // the scroll goes on next turn, and this end is that one's. A reader who took the list meanwhile ends it.
                authoredScrollAnimating = authored
                DispatchQueue.main.async { [weak self, weak scrollView] in
                    guard let self, self.incarnation == token, self.extras?.afterScrollToken == gen,
                          let scrollView, scrollView === self.scrollView else { return }
                    guard !scrollView.scrollsItself else {
                        self.afterScrollAnimation = nil
                        self.authoredScrollAnimating = false
                        self.endScrollToTop()
                        self.scrollDelegateEnded(scrollView)
                        return
                    }
                    if scrollView.window == nil || PixelGrid.same(scrollView.contentOffset, next, in: scrollView) {
                        self.afterScrollAnimation = nil
                        self.scrollViewDidEndScrollingAnimation(scrollView)
                        return
                    }
                    ScrollView.writingOffset { scrollView.setContentOffset(next, animated: true) }
                    if #available(iOS 17.4, tvOS 17.4, *), !scrollView.isScrollAnimating {
                        self.afterScrollAnimation = nil
                        self.scrollViewDidEndScrollingAnimation(scrollView)
                    }
                }
                return
            }
        }
        endScrollToTop()
        presenter?.elementScrolls.revealEnded(scrollView)
        // A smooth correction's driver ends its own motion (`OffsetDriver`);
        // a UIKit animation's end is not its end.
        if let c = presenter?.collections, c.drivesOffset(id) || c.startOwed.contains(id) { return }
        presenter?.collections.animationEnded(id, atTarget: endedAtTarget(scrollView))
        scrollDelegateEnded(scrollView)
    }

    /// UIKit reported the end of a scroll it ran. A snap the scroll held
    /// (`ScrollSnap.State.typeChangeOwed`) is judged a turn later: inside
    /// the callback UIKit still reports the scroll as under way.
    func scrollDelegateEnded(_ sv: UIScrollView) {
        guard let state = scrollSnap, state.typeChangeOwed else { return scrollMayHaveEnded(sv) }
        DispatchQueue.main.async { [weak self, weak sv] in
            guard let self, let sv, self.scrollView === sv, self.scrollSnap === state else { return }
            self.scrollMayHaveEnded(sv)
        }
    }
    /// Whether it started an animation.
    @discardableResult private func followEndIfOwed() -> Bool {
        guard followsEndAfterInteraction, let sv = scrollView else { return false }
        // Keep the follow owed when a finger caught the deceleration or a zoom is active
        guard !sv.isTracking, !sv.isDragging, !sv.isZooming, !sv.isZoomBouncing else { return false }
        followsEndAfterInteraction = false
        let maximum = max(-sv.adjustedContentInset.top, sv.contentSize.height + sv.adjustedContentInset.bottom - sv.bounds.height)
        anchoredScrollTop = maximum
        let target = PixelGrid.offset(CGPoint(x: sv.contentOffset.x, y: maximum), in: sv)
        guard sv.contentOffset.y >= maximum - 80, abs(sv.contentOffset.y - maximum) > 0.5,
              !PixelGrid.same(sv.contentOffset, target, in: sv), !authorOwnsScroll(sv) else { return false }
        let animate = !ExactEnv.agentFreezes && window != nil
        afterScrollAnimation = nil
        followingEndAnimated = animate
        sv.setContentOffset(target, animated: animate)
        return animate
    }

    func trackIntersections(previous: Presenter? = nil, listening: Bool = true) {
        if let previous, intersectListening {
            previous.noteIntersectNode(self, listening: false)
            intersectListening = false
        }
        let current = listening && presenter != nil && handlers.contains("intersect")
        if current != intersectListening {
            presenter?.noteIntersectNode(self, listening: current)
            intersectListening = current
        }
    }

    /// The scroll view reported its offset (`scrollViewDidScroll`).
    func scrollEndMoved(_ sv: UIScrollView) {
        // A collapse (`display: none`) clamps the offset and sends no
        // `scroll`: nothing to end, and not a position to compare with.
        guard (handlers.contains("scrollend") || presenter?.collections.owns(id) == true || presenter?.session?.timerAdmissions.enabled == true), hasLayoutBox else { return }
        let end = scrollEnd ?? ScrollEnd()
        scrollEnd = end
        let left = sv.contentOffset.x + scrollLeftInset(sv), top = sv.contentOffset.y, inset = scrollTopInset(sv), scale = sv.zoomScale
        let userOrAuthor = end.live || sv.isTracking || sv.isDragging || sv.isDecelerating || sv.isZooming || sv.isZoomBouncing || authorOwnsScroll(sv)
        if !userOrAuthor, ScrollEnd.isClamping || (presenter?.applying == true && !ScrollEnd.isScrolling && pendingScrollTop == nil && pendingScrollLeft == nil) {
            end.sync(left: left, top: top, inset: inset, scale: scale)
            return
        }
        guard end.moved(left: left, top: top, inset: inset, scale: scale) else { return }
        // A drag and its deceleration report their end; a touch that only
        // tracks reports none, so the quiet check asks until it lifts.
        if end.live || sv.isDragging || sv.isDecelerating || sv.isZooming || sv.isZoomBouncing { end.hold() } else { settleScrollEnd() }
    }

    /// Once still: ended, unless a touch, an agent drag, a smooth correction
    /// or an element reveal holds it now (asked again then; a touch that never drags
    /// reports no end of its own, a correction's first frame may not have
    /// come yet, and a reveal ends with its animation).
    private func settleScrollEnd() {
        scrollEnd?.settle { [weak self, token = incarnation] in
            guard let self, self.incarnation == token, let sv = self.scrollView else { return }
            if self.scrollEnd?.live == true || self.zoomHeld(sv) || self.authorOwnsScroll(sv) { self.settleScrollEnd() } else { self.endScroll() }
        }
    }

    /// A deceleration or an animation stopped: over, unless a finger caught
    /// it (UIKit stops a fling a finger lands on), which ends when it lifts
    /// or once still, or the app's own scroll took it over: a fling a
    /// `scrollIntoView` stops ends with that scroll, where it rests, not
    /// where the fling stopped (LLP 1070.000 §15).
    func scrollMayHaveEnded(_ sv: UIScrollView) {
        finishPendingSnap()
        if scrollEnd?.live == true || sv.isTracking || sv.isDragging || sv.isZooming || sv.isZoomBouncing || authorOwnsScroll(sv) {
            settleScrollEnd()
        } else {
            scrollEnd?.markQueuedEnd()
            endScroll()
        }
    }

    /// The app's scroll owns the port until it settles (LLP 1070.000 §15):
    /// a list's `scrollIntoView` under way, a smooth correction running or
    /// about to start, an element's reveal, or a smooth `scrollTop` write.
    /// The end-follow moves nothing meanwhile, and the scroll's `scrollend`
    /// waits for it.
    func authorOwnsScroll(_ sv: UIScrollView) -> Bool {
        guard let presenter else { return authoredScrollAnimating }
        return authoredScrollAnimating || presenter.elementScrolls.revealing(sv) != nil || listOwnsScroll
    }

    /// The part of the app's scroll UIKit does not run: a list's `scrollIntoView` under way, or its smooth correction
    /// running or about to start. A reveal and a smooth `scrollTop` write are UIKit's animations, which a scroll view
    /// reports itself where it reports them (`isScrollAnimating`), and their records can outlive them.
    var listOwnsScroll: Bool {
        guard let collections = presenter?.collections else { return false }
        return collections.drivesOffset(id) || collections.startOwed.contains(id) || collections.snapshot(id)?.underWay == true
    }

    /// The scroll is over: its last `scroll` first, then `scrollend`, once.
    func endScroll() {
        finishPendingSnap()
        guard presenter?.views[id] === self, let end = scrollEnd, !end.live else { return }
        guard hasLayoutBox else { end.markDeferredWhileHidden(); return }
        guard end.take() else { return }
        // The last `scroll` may run its handler at once, and a batch it
        // commits may give this view to another node.
        let node = id, token = incarnation
        presenter?.collections.rested(node)
        presenter?.leaves?.scrollEnded()
        sendScrollEvent()
        guard id == node, incarnation == token, presenter?.views[node] === self else { return }
        if handlers.contains("scrollend") { presenter?.scrollend(node) }
        presenter?.session?.timerAdmissions.check()
    }
}
#endif
