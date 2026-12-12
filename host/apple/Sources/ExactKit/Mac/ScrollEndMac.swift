// `scrollend` on AppKit (`ScrollEnd.swift`): a live scroll (a trackpad's,
// its momentum included) ends with `didEndLiveScrollNotification`; a move
// outside one (a mouse wheel's notches, a jump the app wrote) ends once
// still.
#if os(macOS)
import AppKit

extension NodeView {
    /// Replacing an animation owes its end even if the new request or wheel
    /// moves nothing. A following animation or live gesture holds it again.
    func cancelElementScroll() {
        guard let end = scrollEnd, end.elementAnimation != nil, let clip = scroll?.contentView else { return }
        end.elementAnimation = nil
        scroll?.snapSettling = false
        let at = clip.bounds.origin
        NSAnimationContext.runAnimationGroup({ c in c.duration = 0; clip.animator().setBoundsOrigin(at) })
        end.settle { [weak self] in if self?.scrollEnd?.live == false { self?.endScroll() } }
    }

    /// The scroll view's live scrolls, start and end; `nil` drops the old
    /// one's, and what it owed, when the scroll view goes.
    func observeLiveScroll(_ sv: NSScrollView?, replacing old: NSScrollView? = nil) {
        if let old {
            NotificationCenter.default.removeObserver(self, name: NSScrollView.willStartLiveScrollNotification, object: old)
            NotificationCenter.default.removeObserver(self, name: NSScrollView.didEndLiveScrollNotification, object: old)
            NotificationCenter.default.removeObserver(self, name: NSScrollView.didLiveScrollNotification, object: old)
            scrollEnd?.reset()
            if let sv = old as? ChainingScrollView {
                sv.snap = ScrollSnap.State()
                sv.snapWheel?.work.cancel()
                sv.snapWheel = nil
                sv.liveScrolling = false
                if ChainingScrollView.latch.owner === sv {
                    ChainingScrollView.latch = .init()
                    ChainingScrollView.unsentBegan = nil
                }
            }
        }
        guard let sv else { return }
        NotificationCenter.default.addObserver(self, selector: #selector(liveScrollStarted(_:)), name: NSScrollView.willStartLiveScrollNotification, object: sv)
        NotificationCenter.default.addObserver(self, selector: #selector(liveScrollEnded(_:)), name: NSScrollView.didEndLiveScrollNotification, object: sv)
        NotificationCenter.default.addObserver(self, selector: #selector(liveScrollMoved), name: NSScrollView.didLiveScrollNotification, object: sv)
    }
    /// Each move of a live scroll is the person's, though AppKit may run it on
    /// its own thread and send the wheel handler only its first event.
    @objc func liveScrollMoved() { presenter?.personScrolls += 1 }
    @objc func liveScrollStarted(_ note: Notification) {
        presenter?.personScrolls += 1 // a trackpad's or a scroller's: a fragment's scroll not yet made stays unmade (Fragment.swift)
        guard let sv = scroll, note.object as AnyObject? === sv else { return }
        sv.liveScrolling = true
        guard handlers.contains("scrollend") || presenter?.session?.timerAdmissions.enabled == true else { return }
        let end = scrollEnd ?? ScrollEnd()
        scrollEnd = end
        end.live = true
        end.hold()
    }
    @objc func liveScrollEnded(_ note: Notification) {
        guard let sv = scroll, note.object as AnyObject? === sv else { return }
        sv.liveScrolling = false
        if ChainingScrollView.latch.owner === sv {
            ChainingScrollView.latch = .init()
            ChainingScrollView.unsentBegan = nil
        }
        if sv.zoom?.magnifying != true { scrollEnd?.live = false; scrollEnd?.markQueuedEnd() }
        ScrollInsetsMac.flushDeferred(sv)
        // After the other observers of this end: a collection's knob drag
        // puts back the origin it refused (`KnobDrag.ended`) first.
        DispatchQueue.main.async { [weak self] in
            guard let self else { return }
            if let sv = self.scroll, sv.zoom?.pending != nil, !sv.scrollsItself { self.settleZoom() }
            self.endScroll()
        }
    }

    /// The clip view's bounds changed (`clipScrolled`): a move of its origin
    /// owes an end; a resize or visible layout clamp does not.
    func scrollEndMoved() {
        // A collapse (`display: none`) clamps the origin and sends no `scroll`.
        guard (handlers.contains("scrollend") || presenter?.session?.timerAdmissions.enabled == true), hasLayoutBox, let o = scroll?.contentView.bounds.origin else { return }
        let end = scrollEnd ?? ScrollEnd()
        scrollEnd = end
        let scale = scroll?.magnification ?? 1
        if !end.live && end.elementAnimation == nil,
           ScrollEnd.isClamping || (presenter?.applying == true && !ScrollEnd.isScrolling && pendingScrollTop == nil && pendingScrollLeft == nil) {
            end.sync(left: o.x, top: o.y, scale: scale)
            return
        }
        guard end.moved(left: o.x, top: o.y, scale: scale) else { return }
        if end.live || end.elementAnimation != nil { end.hold() } else { end.settle { [weak self] in if self?.scrollEnd?.live == false { self?.endScroll() } } }
    }

    /// The scroll is over: its last `scroll` first, then `scrollend`, once.
    func endScroll() {
        finishPendingSnap()
        guard (handlers.contains("scrollend") || presenter?.session?.timerAdmissions.enabled == true),
              presenter?.views[id] === self, let end = scrollEnd, !end.live, end.elementAnimation == nil else { return }
        guard hasLayoutBox else { end.markDeferredWhileHidden(); return }
        guard end.take() else { return }
        // The last `scroll` may run its handler at once; this view may be gone after, or renewed (`still`).
        let incarnation = incarnation
        sendScrollEvent()
        guard still(incarnation) else { return }
        if handlers.contains("scrollend") { presenter?.scrollend(id) }
        presenter?.session?.timerAdmissions.check()
    }
}
#endif
