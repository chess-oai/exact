// LLP 1123 D13 on AppKit: a box that does not scroll reaches past its laid-out border box into the area that
// reaches it, as an AppKit view's background fills a window to its edge under the title bar: its view is outset on
// the pixel grid and its bounds origin shifted by as much, so its children stay where layout put them while its
// background, border and clicks fill the reached frame. Its layout, its observations, its geometry and its
// accessibility frame keep the laid-out box. A scroller's scroll view grows past its box keeping CSS `scrollTop`
// and `scrollLeft`, and both the scroller's view and every native ancestor between a reached box and its owner's
// view cover the reached frame, painting nothing and taking no own click in the covered strip so AppKit propagates
// `safeAreaInsets` and native hit testing through the hierarchy.
#if os(macOS)
import AppKit

extension NSView {
    /// The direct parent `NodeView` in the native view hierarchy, if any.
    package var parentNode: NodeView? { superview as? NodeView }
}

extension NodeView {
    /// Each edge's distance past its laid-out border box that the box is drawn (`setReach`), zero for most boxes.
    package var reach: NSEdgeInsets {
        guard hasReachState else { return NSEdgeInsetsZero }
        return BoxReach.reaches.object(forKey: self)?.edges ?? NSEdgeInsetsZero
    }

    /// Each edge's distance past its laid-out border box covered to enclose reached descendants or a reached scroll
    /// view so AppKit propagates `safeAreaInsets` natively (LLP 1123 D13).
    package var cover: NSEdgeInsets {
        guard hasReachState else { return NSEdgeInsetsZero }
        return BoxReach.reaches.object(forKey: self)?.cover ?? NSEdgeInsetsZero
    }

    /// Whether this box's frame is outset by either its own reach or ancestor cover.
    package var hasFrameOutset: Bool {
        guard hasReachState, let box = BoxReach.reaches.object(forKey: self) else { return false }
        return !NSEdgeInsetsEqual(box.edges, NSEdgeInsetsZero) || !NSEdgeInsetsEqual(box.cover, NSEdgeInsetsZero)
    }

    /// Its laid-out border box in its own coordinates: where reach or ancestor cover draws it past its frame on the
    /// pixel grid, the box at its origin, as the grid drew it; else its bounds.
    package var laidOutBox: CGRect {
        guard hasFrameOutset || bounds.origin != .zero || presenter?.ownerTerms.isCoverDirty(id) == true, let place = grid else { return bounds }
        return CGRect(origin: .zero, size: place.drawn.size)
    }

    /// Its own painted and hit-testable rectangle in its own coordinates: `laidOutBox` outset by its own
    /// non-scrolling reach, excluding any ancestor-cover strip that holds descendants alone.
    package var ownBox: CGRect {
        guard hasFrameOutset || bounds.origin != .zero || presenter?.ownerTerms.isCoverDirty(id) == true, let place = grid else { return bounds }
        guard let rect = ownReachedRect(at: place) else { return CGRect(origin: .zero, size: place.drawn.size) }
        return CGRect(x: rect.minX - place.drawn.minX, y: rect.minY - place.drawn.minY, width: rect.width, height: rect.height)
    }

    /// Whether `bounds` extends past `ownBox` solely to cover reached descendants or a reached scroll view.
    package var hasCoverPastOwn: Bool {
        guard !NSEdgeInsetsEqual(cover, NSEdgeInsetsZero) || bounds.origin != .zero || presenter?.ownerTerms.isCoverDirty(id) == true else { return false }
        return bounds != ownBox
    }

    /// Its frame as placed on the pixel grid, less what reach or ancestor cover draws past it.
    package var placedFrame: CGRect {
        guard hasFrameOutset || bounds.origin != .zero || presenter?.ownerTerms.isCoverDirty(id) == true, let place = grid else { return frame }
        return frameInScrollDocument(place.drawn)
    }

    /// Stores `reach` without mutating frames yet, returning whether it changed.
    @discardableResult
    func storeReach(_ reach: NSEdgeInsets) -> Bool {
        let state = BoxReach.reaches.object(forKey: self)
        guard state.map({ !NSEdgeInsetsEqual($0.edges, reach) }) ?? !NSEdgeInsetsEqual(reach, NSEdgeInsetsZero) else { return false }
        let box = state ?? BoxReach()
        box.edges = reach
        storeBoxReach(box)
        return true
    }

    /// Draws the box past its laid-out frame by `reach`, top right bottom left (`Kernel::box_reach`,
    /// `Kernel::scroll_terms` for a scroller), or at it again at zero; a scroller's scroll view reaches instead.
    package func setReach(_ reach: NSEdgeInsets) {
        guard storeReach(reach) else { return }
        if scroll != nil {
            if presenter?.isApplying == true {
                if surface?.clippedSelf != true, clipsToBounds != clipsItself { clipsToBounds = clipsItself }
                presenter?.ownerTerms.noteCoverDirty(id)
                return
            }
            return reachScroll()
        }
        guard grid != nil else { return }
        if presenter?.isApplying == true {
            // Defer frame settlement until `OwnerTermsMac.writeScrollers()` settles reaches and covers together
            presenter?.ownerTerms.noteCoverDirty(id)
        } else {
            if let layout = grid?.layout { presenter?.applyFrame(self, layout) }
            syncAncestorsCover()
        }
    }

    /// The scroll view's frame: the box's laid-out box outset by its reach, so a scroller draws past its box into
    /// the area that reaches it without double-outsetting when this view covers `scroll`.
    package var scrollFrame: CGRect {
        let r = reach, b = laidOutBox
        return CGRect(x: b.minX - r.left, y: b.minY - r.top, width: b.width + r.left + r.right, height: b.height + r.top + r.bottom)
    }

    /// Moves `scroll` to `scrollFrame` while keeping CSS `scrollTop`/`scrollLeft` (`ScrollInsetsMac.moving`).
    func placePreparedScroll() {
        guard let sv = scroll else { return }
        ScrollInsetsMac.moving(sv) {
            let next = scrollFrame
            if sv.frame != next { sv.frame = next }
            fitScroll()
        }
        ScrollportBars.raise(in: self)
        syncScrollCorner()
    }

    /// A scroller's scroll view moved to its reach (`scrollFrame`), covering it on this node and native ancestors so
    /// AppKit propagates `safeAreaInsets` natively while keeping CSS `scrollTop` and `scrollLeft` (`ScrollInsetsMac.moving`).
    func reachScroll() {
        guard scroll != nil else { return }
        if surface?.clippedSelf != true, clipsToBounds != clipsItself { clipsToBounds = clipsItself }
        setCover(reach, forceFrame: true)
        syncAncestorsCover()
        placePreparedScroll()
    }

    /// A click at `point`, in the superview's coordinates, in a scroller's reached strip outside its box when an
    /// ancestor stopped covering (e.g. transformed or clipped).
    func scrollReachHit(_ point: NSPoint) -> NSView? {
        guard let sv = scroll, !NSEdgeInsetsEqual(reach, NSEdgeInsetsZero) else { return nil }
        let local = convert(point, from: superview)
        return sv.frame.contains(local) ? sv.hitTest(local) : nil
    }

    /// The outsets past `laidOutBox` this view must cover so AppKit propagates `safeAreaInsets` natively through it
    /// to its reached scroll view or reached descendants (LLP 1123 D13). Computed in pure layout coordinates so
    /// bottom-up cover settlement is independent of prior frames.
    func requiredCover(excluding dropped: NodeView? = nil) -> NSEdgeInsets {
        let transformed = layer.map { !CATransform3DIsIdentity($0.transform) } ?? false
        guard surface == nil, let place = grid, !transformed else { return NSEdgeInsetsZero }
        if scroll != nil { return reach }
        // A view that clips, masks, filters, paints material, or transforms stops reach (D13).
        guard !clipsToBounds, !overflowClips, clipBox == nil, clipPath == nil,
              style["mask_image"] == nil, boxFilter == nil, materialView == nil,
              style["perspective"] == nil
        else { return NSEdgeInsetsZero }
        let size = place.layout.size
        var top: CGFloat = 0, left: CGFloat = 0, bottom: CGFloat = 0, right: CGFloat = 0
        for case let child as NodeView in subviews where child !== dropped && !child.isHidden && child.hasFrameOutset {
            if let l = child.layer, !CATransform3DIsIdentity(l.transform) { continue }
            guard let cPlace = child.grid else { continue }
            let cr = child.reach, cc = child.cover, l = cPlace.layout
            top = max(top, -(l.minY - max(cr.top, cc.top)))
            left = max(left, -(l.minX - max(cr.left, cc.left)))
            bottom = max(bottom, l.maxY + max(cr.bottom, cc.bottom) - size.height)
            right = max(right, l.maxX + max(cr.right, cc.right) - size.width)
        }
        return NSEdgeInsets(top: top, left: left, bottom: bottom, right: right)
    }

    /// Sets `cover` and updates `frame`/`bounds.origin` to enclose both own reach and cover.
    @discardableResult
    func setCover(_ next: NSEdgeInsets, forceFrame: Bool = false) -> Bool {
        let changed = !NSEdgeInsetsEqual(next, cover)
        guard changed || forceFrame else { return false }
        let wasCoveredPastOwn = hasCoverPastOwn
        let oldOwn = wasCoveredPastOwn ? ownBox : .zero
        if let state = BoxReach.reaches.object(forKey: self) {
            state.cover = next
            storeBoxReach(state)
        } else if !NSEdgeInsetsEqual(next, NSEdgeInsetsZero) {
            let state = BoxReach()
            state.cover = next
            storeBoxReach(state)
        }
        var moved = false
        if let place = grid {
            let r = reached(place)
            let framed = r.map { frameInScrollDocument($0.frame) } ?? frameInScrollDocument(place.drawn)
            let origin = r?.origin ?? .zero
            let originChanged = bounds.origin != origin
            moved = frame != framed || originChanged
            if frame != framed {
                frame = framed
                arrangeShift = .zero
            }
            if originChanged {
                setBoundsOrigin(origin)
                if hasBoxPaint || clipsToBounds || clipBox != nil || scroll != nil || boxExtension != nil { applyClipRadius() }
            }
            if moved || forceFrame {
                textRasterGeometryChanged()
                if scroll != nil, presenter?.ownerTerms.terms[id] == nil, scroll?.frame != scrollFrame {
                    placePreparedScroll()
                }
                ScrollportBars.raise(in: self)
                presenter?.fixedOverlay.raise(in: self)
                if let m = metal, m.frame != laidOutBox { m.frame = laidOutBox }
                if let o = overlay, o.frame != laidOutBox { o.frame = laidOutBox }
                placeExtension()
                placeWeb()
                applyShadow()
                applyTransform()
                layoutContent()
                presenter?.stickies.regridded(id)
            }
        }
        let isCoveredPastOwn = hasCoverPastOwn
        if wasCoveredPastOwn != isCoveredPastOwn || (isCoveredPastOwn && oldOwn != ownBox) {
            refreshPaintForCover()
        }
        return changed || moved
    }

    /// Updates `cover` on every `NodeView` ancestor up to the enclosing owner view.
    func syncAncestorsCover(excluding dropped: NodeView? = nil) {
        var parent = parentNode
        var exclude = dropped
        while let ancestor = parent {
            let next = ancestor.requiredCover(excluding: exclude)
            exclude = nil
            let changed = ancestor.setCover(next)
            if !changed { break }
            parent = ancestor.parentNode
        }
    }

    /// Recomputes `cover` for this view and its ancestors when a stopper or reach changes.
    func syncCoverAfterReachChange() {
        if presenter?.isApplying == true {
            presenter?.ownerTerms.noteCoverDirty(id)
            return
        }
        let next = requiredCover()
        setCover(next, forceFrame: true)
        syncAncestorsCover()
    }

    /// Keeps ancestor cover in sync when a reached or covered child changes visibility.
    func coverHiddenChanged() {
        guard let parent = parentNode,
              hasFrameOutset || !NSEdgeInsetsEqual(parent.cover, NSEdgeInsetsZero) else { return }
        if presenter?.isApplying == true {
            presenter?.ownerTerms.noteCoverDirty(parent.id)
        } else {
            syncAncestorsCover()
        }
    }

    /// Keeps the departing parent's cover in sync before this child leaves it.
    func coverWillMove(to newSuperview: NSView?) {
        guard let old = parentNode, old !== newSuperview,
              hasFrameOutset || !NSEdgeInsetsEqual(old.cover, NSEdgeInsetsZero) else { return }
        if presenter?.isApplying == true {
            presenter?.ownerTerms.noteCoverDirty(old.id)
        } else {
            syncAncestorsCover(excluding: self)
        }
    }

    /// Keeps the arriving parent's cover in sync after this child joins it.
    func coverDidMoveToSuperview() {
        guard hasFrameOutset, let parent = parentNode else { return }
        if presenter?.isApplying == true {
            presenter?.ownerTerms.noteCoverDirty(parent.id)
        } else {
            syncAncestorsCover()
        }
    }

    /// Recomputes cover when this node's transform toggles between identity and non-identity.
    func coverTransformChanged() {
        guard hasFrameOutset || parentNode.map({ !NSEdgeInsetsEqual($0.cover, NSEdgeInsetsZero) }) == true else { return }
        syncCoverAfterReachChange()
    }

    /// Recomputes cover when a D13 stopper style property changes on a node with cover or children.
    func coverStyleChanged(from old: NodeStyle, to s: NodeStyle) {
        guard !NSEdgeInsetsEqual(cover, NSEdgeInsetsZero) || !subviews.isEmpty else { return }
        guard old["overflow_x"] != s["overflow_x"] || old["overflow_y"] != s["overflow_y"]
            || old["clip_path"] != s["clip_path"] || old["mask_image"] != s["mask_image"]
            || old["filter"] != s["filter"] || old["backdrop_filter"] != s["backdrop_filter"]
            || old["perspective"] != s["perspective"] else { return }
        if presenter?.isApplying == true {
            presenter?.ownerTerms.noteCoverDirty(id)
            return
        }
        let next = requiredCover()
        guard !NSEdgeInsetsEqual(next, cover) else { return }
        setCover(next, forceFrame: false)
        syncAncestorsCover()
    }

    /// Repaints the box's layer when its cover-only strip appears, changes, or disappears.
    func refreshPaintForCover() {
        layerPaintCache = nil
        applyBoxLayer()
        applyShadow()
        needsDisplay = true
    }

    private func storeBoxReach(_ state: BoxReach) {
        if NSEdgeInsetsEqual(state.edges, NSEdgeInsetsZero) && NSEdgeInsetsEqual(state.cover, NSEdgeInsetsZero) {
            BoxReach.reaches.removeObject(forKey: self)
            hasReachState = false
        } else {
            BoxReach.reaches.setObject(state, forKey: self)
            hasReachState = true
        }
    }

    /// Its frame drawn past `place` by its own non-scrolling reach on the pixel grid, or `nil` when it has none.
    private func ownReachedRect(at place: GridPlace) -> CGRect? {
        let r = reach
        guard scroll == nil, surface == nil, !NSEdgeInsetsEqual(r, NSEdgeInsetsZero), let presenter else { return nil }
        let origin = presenter.gridOrigin(above: self)
        let outset = CGRect(x: place.layout.minX - r.left, y: place.layout.minY - r.top,
                            width: place.layout.width + r.left + r.right, height: place.layout.height + r.top + r.bottom)
        return PixelGrid.place(outset, in: origin, scale: presenter.gridScale(under: origin)).drawn
    }

    /// Its frame drawn past `place` by its own reach and ancestor cover on the pixel grid, and the bounds origin that
    /// keeps its children where layout put them; `nil` where neither applies.
    func reached(_ place: GridPlace) -> (frame: CGRect, origin: CGPoint)? {
        guard surface == nil, hasFrameOutset, let presenter else { return nil }
        let base = place.drawn
        var rect = ownReachedRect(at: place) ?? base
        let c = cover
        if !NSEdgeInsetsEqual(c, NSEdgeInsetsZero) {
            let origin = presenter.gridOrigin(above: self)
            let outset = CGRect(x: place.layout.minX - c.left, y: place.layout.minY - c.top,
                                width: place.layout.width + c.left + c.right, height: place.layout.height + c.top + c.bottom)
            rect = rect.union(PixelGrid.place(outset, in: origin, scale: presenter.gridScale(under: origin)).drawn)
        }
        guard rect != base else { return nil }
        return (rect, CGPoint(x: rect.minX - base.minX, y: rect.minY - base.minY))
    }
}

/// A box's reach and ancestor cover, kept beside its view while either is non-zero (`NodeView.reach`, `cover`).
final class BoxReach {
    var edges: NSEdgeInsets = NSEdgeInsetsZero
    var cover: NSEdgeInsets = NSEdgeInsetsZero

    nonisolated(unsafe) static let reaches = NSMapTable<NodeView, BoxReach>.weakToStrongObjects()
}

extension Presenter {
    /// Gives the box `id` its reach (LLP 1123 D13), each edge's distance past its laid-out border box, as the
    /// runtime's `reach` op gives it (`Kernel::box_reach`).
    package func setReach(_ id: UInt32, _ reach: NSEdgeInsets) {
        views[id]?.setReach(reach)
    }
}
#endif
