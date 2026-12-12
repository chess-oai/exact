// A node's scroll view on macOS: the scroll events it sends, the offsets the
// author writes, and its document's size.
#if os(macOS)
import AppKit

extension NSScrollView {
    /// Effective clip-origin scroll range accounting for `contentInsets` and magnification (`ScrollInsetsMac`).
    package var scrollRange: (minX: CGFloat, maxX: CGFloat, minY: CGFloat, maxY: CGFloat) {
        let i = contentInsets, z = max(magnification, 0.01)
        let port = contentView.bounds.size
        let doc = documentView?.frame.size ?? port
        let minX = -i.left / z, minY = -i.top / z
        let maxX = max(minX, doc.width + i.right / z - port.width)
        let maxY = max(minY, doc.height + i.bottom / z - port.height)
        return (minX, maxX, minY, maxY)
    }

    /// The clip bounds inset by `contentInsets` in document coordinates: the unobstructed scrollport.
    package var visibleScrollport: NSRect {
        let b = contentView.bounds, i = contentInsets, z = max(magnification, 0.01)
        return NSRect(x: b.minX + i.left / z, y: b.minY + i.top / z,
                      width: max(0, b.width - (i.left + i.right) / z),
                      height: max(0, b.height - (i.top + i.bottom) / z))
    }

    /// Whether AppKit is currently running a live scroll (trackpad drag, momentum coast, or scrollbar drag)
    /// on this scroll view.
    package var liveScrollingNow: Bool {
        if let sv = self as? ChainingScrollView { return sv.liveScrolling }
        if let page = self as? PageScrollView { return page.liveScrolling }
        return ScrollInsetsMac.claim(of: self)?.liveScrolling == true
    }

    /// Whether AppKit owns this scroll view's motion right now (live scroll or live pinch magnification).
    package var scrollsItself: Bool {
        if let sv = self as? ChainingScrollView { return sv.liveScrolling || sv.zoom?.magnifying == true }
        if let page = self as? PageScrollView { return page.liveScrolling }
        return ScrollInsetsMac.claim(of: self)?.liveScrolling == true
    }

    /// Half a device pixel in the clip's document coordinates (`1 / (scale * magnification)`).
    package var scrollReadBackHalfPixel: CGFloat {
        0.5 / (max(pixelScale ?? window?.backingScaleFactor ?? 1, 1) * max(magnification, 0.01))
    }
}

extension NodeView {
    /// Tear down observers, zoom, insets, and scroll-chaining latch when a node drops its scroll view.
    func detachScroll(_ sv: ChainingScrollView) {
        NotificationCenter.default.removeObserver(self, name: NSView.boundsDidChangeNotification, object: sv.contentView)
        observeLiveScroll(nil, replacing: sv)
        sv.zoom?.detach()
        sv.zoom = nil
        ScrollInsetsMac.release(sv)
        ScrollInsetsMac.clearPendingMove(sv)
        sv.pointerOwner = nil
        sv.collectionWillScroll = nil
    }

    @objc func clipScrolled() {
        // A collection's knob keeps the offset the reader saw (CollectionMac.swift).
        if let sv = scroll, presenter?.collections.admitsScroll(sv) == false { return }
        if let sv = scroll {
            let o = sv.contentView.bounds.origin, r = sv.scrollRange
            presenter?.onScrolled?(id, Double(o.x - sv.contentShift.x - r.minX), Double(o.y - sv.contentShift.y - r.minY))
        }
        if let sv = scroll { presenter?.session?.frameHealth.trackScrolled(sv) }
        presenter?.stickies.scrolled(id)
        // Queue the authored `scroll` event before collection fill requests so
        // an app rebase triggered on scroll lands before a deferred fill slice
        // for the pre-shift window (and `deferPostSync` can push that fill to
        // the next display frame).
        queueScrollEvent()
        presenter?.collectionScrolled(id)
        presenter?.transformGeometry.changed(); presenter?.tipsScrolled()
        presenter?.videoVisibility?.changed()
        // The list window and the text bands follow the scroll; they are not
        // part of it (`Presenter.scrolled`).
        presenter?.scrolled(id: id)
        repaintThrough(); scrollEndMoved()
    }

    private func queueScrollEvent() {
        guard handlers.contains("scroll"), !scrollEventQueued else { return }
        scrollEventQueued = true
        DispatchQueue.main.async { [weak self] in
            guard let self else { return }
            self.scrollEventQueued = false
            self.sendScrollEvent()
        }
    }
    func sendScrollEvent() {
        if let sv = scroll, let zoom = sv.zoom { return sendZoomScrollEvent(sv, zoom) }
        guard handlers.contains("scroll"), let sv = scroll, presenter?.views[id] === self, hasLayoutBox else { return }
        let metrics = liveScrollMetrics(sv)
        let point = NSPoint(x: metrics[0], y: metrics[1])
        guard point != lastScrollEvent else { return }
        lastScrollEvent = point
        presenter?.scroll(id, metrics)
    }

    func applyPendingScroll(instant: Bool = false) {
        defer { pendingScrollTop = nil; pendingScrollLeft = nil }
        guard let sv = scroll, sv.documentView != nil else { return }
        guard hasLayoutBox else {
            if hiddenScroll == nil { hiddenScroll = beforeLayoutScroll ?? .zero }
            return
        }
        let r = sv.scrollRange
        if let saved = hiddenScroll {
            hiddenScroll = nil
            let target = NSPoint(
                x: min(max(saved.x + sv.contentShift.x + r.minX, r.minX), r.maxX),
                y: min(max(saved.y + sv.contentShift.y + r.minY, r.minY), r.maxY))
            if sv.contentView.bounds.origin != target {
                ChainingScrollView.writingOffset { sv.contentView.scroll(to: target) }
                sv.reflectScrolledClipView(sv.contentView)
            }
        }
        guard pendingScrollTop != nil || pendingScrollLeft != nil else { return }
        cancelElementScroll()
        let y = pendingScrollTop.map { let v = CGFloat($0) + sv.contentShift.y + r.minY; return v == sv.contentView.bounds.minY ? sv.contentView.bounds.minY : min(max(v, r.minY), r.maxY) } ?? sv.contentView.bounds.minY
        let x = pendingScrollLeft.map { let v = CGFloat($0) + sv.contentShift.x + r.minX; return v == sv.contentView.bounds.minX ? sv.contentView.bounds.minX : min(max(v, r.minX), r.maxX) } ?? sv.contentView.bounds.minX
        let raw = NSPoint(x: x, y: y), at = sv.contentView.bounds.origin
        // CSS Scroll Snap 1 §4.1.2: snap an authored programmatic scroll destination along each snap axis
        // (with `release: raw` so explicit jumps ignore `scroll-snap-stop: always`).
        let snapped = snappedOrigin(raw, release: raw)
        let target = snapped.map { sv.contentView.constrainBoundsRect(NSRect(origin: $0, size: sv.contentView.bounds.size)).origin } ?? raw
        if snapped == nil {
            if abs(target.x - at.x) > 0.5 { sv.snap.rested[0] = .init() }
            if abs(target.y - at.y) > 0.5 { sv.snap.rested[1] = .init() }
        }
        guard at != target else { return }
        // `scroll-behavior: smooth` (CSS) animates a prop write, never a
        // reader's own scroll. Under the agent's frozen clock it lands at once,
        // so `layout` reads the target.
        // It holds the scroller's `scrollend`, and owns its offset, until it lands, as a reveal does.
        if !instant && style["scroll_behavior"]?.string == "smooth" && !ExactEnv.agentFreezes {
            let token = UUID(), end = scrollEnd ?? ScrollEnd()
            scrollEnd = end; end.elementAnimation = token; end.hold()
            NSAnimationContext.runAnimationGroup({ _ in sv.contentView.animator().setBoundsOrigin(target) }, completionHandler: { [weak self] in
                sv.reflectScrolledClipView(sv.contentView)
                guard end.elementAnimation == token else { return }
                end.elementAnimation = nil; self?.endScroll()
            })
        } else {
            ChainingScrollView.writingOffset { sv.contentView.scroll(to: target) }
            sv.reflectScrolledClipView(sv.contentView)
        }
    }

    package func fitScroll() {
        presenter?.scrollFitOwed.remove(id)
        guard let scroll, let document = scroll.documentView else { return }
        let r = reach, z = max(scroll.magnification, 0.01), port = scroll.contentView.bounds.size
        let origin = scroll.kernelDocumentOrigin, o = contentGridOrigin, s = presenter?.gridScale ?? 1
        let visible = CGSize(width: port.width - (r.left + r.right) / z, height: port.height - (r.top + r.bottom) / z) // the laid-out port, no reach's (LLP 1123 D13)
        let newShift = CGPoint(
            x: contentOrigin.x < 0 ? max(0, -PixelGrid.length(contentOrigin.x, from: o, vertical: false, scale: s)) : 0,
            y: contentOrigin.y < 0 ? max(0, -PixelGrid.length(contentOrigin.y, from: o, vertical: true, scale: s)) : 0)
        var size = CGSize(width: max(PixelGrid.length(content.width, from: o, vertical: false, scale: s) - origin.x, visible.width + newShift.x),
                          height: max(PixelGrid.length(content.height, from: o, vertical: true, scale: s) - origin.y, visible.height + newShift.y)) // ending where its last edge is drawn (`PixelGridMac.swift`)
        if let height = presenter?.tables.feeds[id]?.sectionDocumentHeight { size.height = max(size.height, height) }
        let oldShift = scroll.contentShift, before = scroll.contentView.bounds.origin
        if case let size = scroll.zoom?.child?.grid?.layout.size ?? size, document.frame.size != size { document.setFrameSize(size) }
        let docOrigin = NSPoint(x: -newShift.x, y: -newShift.y)
        if document.bounds.origin != docOrigin { document.setBoundsOrigin(docOrigin) }
        if newShift != oldShift {
            scroll.contentShift = newShift
            let range = scroll.scrollRange
            let live = scroll.scrollsItself
            let desired = !live && presenter?.isApplying == true && beforeLayoutScroll != nil
                ? NSPoint(x: beforeLayoutScroll!.x + newShift.x + range.minX, y: beforeLayoutScroll!.y + newShift.y + range.minY)
                : NSPoint(x: before.x + newShift.x - oldShift.x, y: before.y + newShift.y - oldShift.y)
            let target = live ? desired : NSPoint(x: min(max(desired.x, range.minX), range.maxX), y: min(max(desired.y, range.minY), range.maxY))
            let at = scroll.contentView.bounds.origin, half = scroll.scrollReadBackHalfPixel
            if abs(at.x - target.x) > half || abs(at.y - target.y) > half {
                ChainingScrollView.writingOffset { scroll.contentView.scroll(to: target) }
                scroll.reflectScrolledClipView(scroll.contentView)
            }
        }
    }
}
#endif
