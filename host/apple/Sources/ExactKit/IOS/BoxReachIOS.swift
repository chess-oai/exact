// LLP 1123 D13: a box that does not scroll reaches past its laid-out border box into the area that
// reaches it, as a UIKit view's background colour fills it to the screen's edge: its native view is
// outset on the pixel grid while `bounds.origin` stays `.zero` and `laidOutOrigin` records where
// `laidOutBox` sits inside `bounds`, so UIKit propagates `safeAreaInsets` natively without stale
// `bounds.origin` caches while children stay where layout put them and background, border, and
// touches fill the reached frame. Its layout, its observations, its geometry and its accessibility
// frame keep the laid-out box. A scroller's scroll view grows past its box (`PageEdgesIOS.swift`),
// and both the scroller's view and every native ancestor between a reached box and its owner's view
// cover the reached frame, painting nothing and taking no own touch in the covered strip so UIKit
// propagates `safeAreaInsets` natively.
#if os(iOS) || os(tvOS)
import UIKit

extension UIView {
    /// The direct parent `NodeView` in the native view hierarchy, if any.
    package var parentNode: NodeView? { superview as? NodeView }
}

extension NodeView {
    /// Its laid-out border box in its own coordinates: where reach or ancestor cover draws it past
    /// its frame on the pixel grid, the box at `laidOutOrigin`, as the grid drew it; else its bounds.
    package var laidOutBox: CGRect {
        guard hasFrameOutset || laidOutOrigin != .zero, let place = grid else { return bounds }
        return CGRect(origin: laidOutOrigin, size: place.drawn.size)
    }

    /// Its frame as placed on the pixel grid in its superview's coordinates, less what reach or
    /// ancestor cover draws past it.
    package var placedFrame: CGRect {
        guard hasFrameOutset || laidOutOrigin != .zero, let place = grid else { return frame }
        return unreachedFrameInParent(at: place)
    }

    /// The box's own painted and hit-testable rectangle in its own coordinates: `laidOutBox` outset
    /// by its own non-scrolling reach, excluding any ancestor-cover strip that holds descendants alone.
    package var ownBox: CGRect {
        guard hasFrameOutset || laidOutOrigin != .zero, let place = grid else { return bounds }
        guard let rect = ownReachedRect(at: place) else { return CGRect(origin: laidOutOrigin, size: place.drawn.size) }
        let base = unreachedFrame(at: place)
        return CGRect(x: laidOutOrigin.x + rect.minX - base.minX,
                      y: laidOutOrigin.y + rect.minY - base.minY,
                      width: rect.width, height: rect.height)
    }

    /// Whether `bounds` extends past `ownBox` solely to cover reached descendants or a reached scroll view.
    package var hasCoverPastOwn: Bool {
        guard cover != .zero || laidOutOrigin != .zero else { return false }
        return bounds != ownBox
    }

    /// Origin of this node's layout parent's `laidOutBox` in `superview`'s UIKit coordinates, zero
    /// inside scroll views, scrollport bar holders, and owner views.
    var parentLaidOutOrigin: CGPoint {
        if let parent = parentNode { return parent.laidOutOrigin }
        guard let holder = superview as? FixedHolder,
              let parent = presenter?.fixedOverlay.owner(of: holder),
              parent.laidOutOrigin != .zero, parent.scrollView == nil else { return .zero }
        return parent.convert(parent.laidOutOrigin, to: holder)
    }

    /// Unreached frame on the pixel grid shifted into `superview`'s UIKit coordinates.
    func unreachedFrameInParent(at place: GridPlace) -> CGRect {
        let base = unreachedFrame(at: place)
        let shift = parentLaidOutOrigin
        return shift == .zero ? base : base.offsetBy(dx: shift.x, dy: shift.y)
    }

    /// A box that does not scroll drawn past its laid-out frame by `reach` (`setReach`).
    func reachBox(_ reach: UIEdgeInsets) {
        guard reach != self.reach || !reachGiven else { return }
        more.reachGiven = true
        more.reach = reach
        guard grid != nil else { return }
        if presenter?.applying == true {
            // Defer frame settlement until `OwnersIOS.writeScrollers()` settles reaches and covers together
            presenter?.owners.noteCoverDirty(id)
        } else {
            let chain = collectCoverChain(from: self)
            applyCoverChainTopDown(chain)
        }
    }

    /// Applies `reached` (or the unreached frame at `place`) to `frame` and `laidOutOrigin` while
    /// keeping `bounds.origin == .zero`, preserving any 2D or 3D presentation transform and keeping
    /// dependent geometry aligned to `laidOutBox`/`ownBox`. Returns whether `frame` itself changed.
    @discardableResult
    func applyReachFrame(_ r: (frame: CGRect, origin: CGPoint)?, at place: GridPlace,
                         excludingChildren: Set<UInt32> = []) -> Bool {
        let wasCoveredPastOwn = hasCoverPastOwn
        let oldOwn = wasCoveredPastOwn ? ownBox : .zero
        let shift = parentLaidOutOrigin
        let framed = r?.frame ?? unreachedFrameInParent(at: place)
        let origin = r?.origin ?? .zero
        let savedTransform = layer.transform
        let hadTransform = !CATransform3DIsIdentity(savedTransform)
        if hadTransform { layer.transform = CATransform3DIdentity }
        let frameChanged = frame != framed
        let originChanged = laidOutOrigin != origin
        if frameChanged { frame = framed }
        if bounds.origin != .zero { bounds.origin = .zero }
        if originChanged, origin != .zero || extras != nil { more.laidOutOrigin = origin }
        if shift != appliedParentOrigin, shift != .zero || extras != nil { more.appliedParentOrigin = shift }
        if hadTransform { layer.transform = savedTransform }
        if hadTransform || frameChanged || originChanged { applyTransform() }
        if frameChanged || originChanged {
            placeExtension()
            if scrollportHolder != nil { ScrollportBars.raise(in: self) }
            presenter?.fixedOverlay.raise(in: self)
            if let m = metal, m.frame != laidOutBox { m.frame = laidOutBox }
            if let o = overlay, o.frame != laidOutBox { o.frame = laidOutBox }
            if scrollView == nil, web != nil {
                web?.frame = ownBox
                syncWebObscured()
            }
            if materialView != nil || glassSlot != nil { sizeMaterial() }
            fitArrangement()
            if self === presenter?.navigation.container { presenter?.navigation.fitOwner() }
            presenter?.menus.framed(self)
            presenter?.stickies.regridded(id)
        }
        if originChanged {
            if isParagraph, textRaster != nil { placeTextRaster() }
            if field != nil { layoutField() }
            if textArea != nil { layoutTextArea() }
            if hasSymbol { layoutSymbol() }
            if kind == "svg" || kind == "canvas2d" || props["listMarker"] != nil { layoutContent() }
            if columnRulesLayer != nil { layoutColumnRules() }
            video?.layout()
            if kind == "native" { presenter?.session?.natives.laidOut(self) }
            repositionChildrenForOriginChange(excluding: excludingChildren)
        }
        let isCoveredPastOwn = hasCoverPastOwn
        let coverPaintStale = isCoveredPastOwn && (oldOwn != ownBox || frameChanged || originChanged
            || (boxFill != nil && boxFill?.frame != ownBox)
            || (boxBorder != nil && boxBorder?.frame != ownBox))
        if wasCoveredPastOwn != isCoveredPastOwn || coverPaintStale {
            refreshPaintForCover()
        }
        return frameChanged
    }

    /// Repositions direct non-scrolling child views and flat leaves after this node's
    /// `laidOutOrigin` changed, skipping children that a top-down cover pass updates directly.
    func repositionChildrenForOriginChange(excluding skip: Set<UInt32> = []) {
        guard scrollView == nil else { return }
        func visit(_ holder: UIView) {
            for case let child as NodeView in holder.subviews where !skip.contains(child.id) {
                guard let place = child.grid else { continue }
                child.moveOrPlace {
                    child.applyReachFrame(child.reached(place), at: place, excludingChildren: skip)
                }
            }
        }
        visit(container)
        for sub in subviews where sub is FixedHolder { visit(sub) }
        presenter?.flats.regrid(parent: self)
        if presenter?.applying == false { presenter?.flats.flush() }
    }

    /// Stores `next` as `cover` without mutating frames yet (Phase 1 of two-phase cover settlement).
    @discardableResult
    func storeCover(_ next: UIEdgeInsets) -> Bool {
        guard next != cover else { return false }
        if next != .zero || extras != nil { more.cover = next }
        return true
    }

    /// Applies the current `reach`/`cover` to `frame` and `laidOutOrigin` (Phase 2 of two-phase
    /// cover settlement). Returns whether `frame` itself changed.
    @discardableResult
    func applyCoverFrame(excludingChildren: Set<UInt32> = []) -> Bool {
        guard let place = grid else { return false }
        var frameMoved = false
        moveOrPlace {
            frameMoved = applyReachFrame(reached(place), at: place, excludingChildren: excludingChildren)
        }
        return frameMoved
    }

    /// Updates `cover` bottom-up from `start` through every `NodeView` ancestor whose cover
    /// changes, returning the ordered bottom-up chain needing top-down frame application.
    func collectCoverChain(from start: NodeView, excluding dropped: NodeView? = nil) -> [NodeView] {
        var chain: [NodeView] = [start]
        start.storeCover(start.requiredCover(excluding: dropped))
        var parent = start.parentNode
        var exclude: NodeView? = nil
        while let ancestor = parent {
            let next = ancestor.requiredCover(excluding: exclude)
            exclude = nil
            if !ancestor.storeCover(next) { break }
            chain.append(ancestor)
            parent = ancestor.parentNode
        }
        return chain
    }

    /// Applies `chain` (ordered bottom-up) top-down so every parent's `laidOutOrigin` stands before
    /// its child's frame is computed. Returns the highest node whose `frame` actually changed.
    @discardableResult
    func applyCoverChainTopDown(_ chain: [NodeView]) -> NodeView? {
        let ids = Set(chain.map(\.id))
        var highestFrameMoved: NodeView?
        for node in chain.reversed() {
            if node.applyCoverFrame(excludingChildren: ids), highestFrameMoved == nil {
                highestFrameMoved = node
            }
        }
        return highestFrameMoved
    }

    /// Recomputes `cover` for this view and its ancestors after `reach` was cleared (`forgetReach`).
    func syncCoverAfterReachChange() {
        if presenter?.applying == true {
            presenter?.owners.noteCoverDirty(id)
            return
        }
        let chain = collectCoverChain(from: self)
        applyCoverChainTopDown(chain)
    }

    /// Keeps cover in sync when a node's 2D/3D transform transitions between identity and non-identity.
    func coverTransformChanged() {
        // Only a view with its own reach or cover contributes to ancestor cover (`requiredCover`)
        guard hasFrameOutset else { return }
        let parent = parentNode
        if presenter?.applying == true {
            presenter?.owners.noteCoverDirty(id)
            if let parent { presenter?.owners.noteCoverDirty(parent.id) }
            return
        }
        let chain = collectCoverChain(from: self)
        let highest = applyCoverChainTopDown(chain)
        // Flush UIKit's safe-area propagation when a covering frame actually grew or shrank before
        // `transformChanged` writes D14 insets synchronously.
        if let root = highest?.superview, window != nil {
            root.setNeedsLayout()
            root.layoutIfNeeded()
        }
    }

    /// Recomputes cover when a D13 stopper style property changes on a node with cover or children.
    func coverStyleChanged(from old: NodeStyle, to s: NodeStyle) {
        guard cover != .zero || !subviews.isEmpty else { return }
        guard old["overflow_x"] != s["overflow_x"] || old["overflow_y"] != s["overflow_y"]
            || old["clip_path"] != s["clip_path"] || old["mask_image"] != s["mask_image"]
            || old["filter"] != s["filter"] || old["backdrop_filter"] != s["backdrop_filter"]
            || old["perspective"] != s["perspective"] else { return }
        if presenter?.applying == true {
            presenter?.owners.noteCoverDirty(id)
            return
        }
        guard requiredCover() != cover else { return }
        let chain = collectCoverChain(from: self)
        applyCoverChainTopDown(chain)
    }

    /// The outsets past `laidOutBox` this view must cover so UIKit propagates safe-area insets
    /// through it to its reached scroll view or reached descendants (LLP 1123 D13). Computed in
    /// pure layout coordinates so bottom-up cover computation is independent of prior frames.
    func requiredCover(excluding dropped: NodeView? = nil) -> UIEdgeInsets {
        guard surface == nil, let place = grid, CATransform3DIsIdentity(layer.transform) else { return .zero }
        if scrollView != nil { return reach }
        // A view that clips, masks, filters, paints material, or transforms stops reach (D13).
        guard !clipsToBounds, !overflowClips, clipBox == nil, clipPath == nil,
              style["mask_image"] == nil, boxFilter == nil, materialView == nil,
              style["perspective"] == nil
        else { return .zero }
        let size = place.drawn.size
        var top: CGFloat = 0, left: CGFloat = 0, bottom: CGFloat = 0, right: CGFloat = 0
        for case let child as NodeView in subviews where child !== dropped && !child.isHidden
            && child.hasFrameOutset && CATransform3DIsIdentity(child.layer.transform) {
            guard let cPlace = child.grid else { continue }
            let r = child.reachedUnshiftedRect(at: cPlace) ?? child.unreachedFrame(at: cPlace)
            top = max(top, -r.minY)
            left = max(left, -r.minX)
            bottom = max(bottom, r.maxY - size.height)
            right = max(right, r.maxX - size.width)
        }
        return UIEdgeInsets(top: top, left: left, bottom: bottom, right: right)
    }

    /// Updates `cover` on every `NodeView` ancestor up to the enclosing owner view in two phases
    /// (bottom-up cover calculation, top-down frame application), returning the highest ancestor
    /// whose `frame` itself changed.
    @discardableResult
    func syncAncestorsCover(excluding dropped: NodeView? = nil) -> NodeView? {
        guard let first = parentNode else { return nil }
        var chain: [NodeView] = []
        var cur: NodeView? = first
        var exclude = dropped
        while let ancestor = cur {
            let next = ancestor.requiredCover(excluding: exclude)
            exclude = nil
            if !ancestor.storeCover(next) { break }
            chain.append(ancestor)
            cur = ancestor.parentNode
        }
        guard !chain.isEmpty else { return nil }
        return applyCoverChainTopDown(chain)
    }

    /// Repaints the box's layer when its cover-only strip appears, changes, or disappears.
    func refreshPaintForCover() {
        let hasBorder = style["border_width"] != nil || style["border_width_top"] != nil
            || style["border_width_right"] != nil || style["border_width_bottom"] != nil
            || style["border_width_left"] != nil
        let hasRadius = style["border_radius"] != nil || style["border_radius_top_left"] != nil
            || style["border_radius_top_right"] != nil || style["border_radius_bottom_right"] != nil
            || style["border_radius_bottom_left"] != nil
        let paints = layer.backgroundColor != nil || layer.borderWidth > 0 || layer.cornerRadius > 0
            || boxFill != nil || boxBorder != nil || boxGradient != nil || boxPattern != nil
            || shadowCaster != nil || insetCaster != nil || hasOwnBoxShadow || boxDrawn || imageLayer != nil
            || style["background_color"] != nil || style["background_image"] != nil
            || style["box_shadow"] != nil || hasBorder || hasRadius
        guard paints else { return }
        applyBoxLayer()
        applyGradientLayer()
        if imageLayer != nil { applyImageLayer() }
        if drawsPaint { setNeedsDisplay() }
    }

    /// Keeps ancestor cover in sync when a reached or covered child changes visibility.
    func coverHiddenChanged() {
        guard let parent = parentNode, hasFrameOutset || parent.cover != .zero else { return }
        if presenter?.applying == true {
            presenter?.owners.noteCoverDirty(parent.id)
        } else {
            syncAncestorsCover()
        }
    }

    /// Keeps the departing parent's cover in sync before this child leaves it.
    func coverWillMove(to newSuperview: UIView?) {
        guard let old = parentNode, old !== newSuperview, hasFrameOutset || old.cover != .zero else { return }
        if presenter?.applying == true {
            presenter?.owners.noteCoverDirty(old.id)
        } else {
            syncAncestorsCover(excluding: self)
        }
    }

    /// Keeps the arriving parent's cover and this child's shifted frame in sync after it joins a superview.
    func coverDidMoveToSuperview() {
        // Only reconcile when the enclosing cover shift actually changed; otherwise
        // leave externally positioned or transformed views untouched.
        if grid != nil, parentLaidOutOrigin != appliedParentOrigin {
            if presenter?.applying == true {
                presenter?.owners.noteCoverDirty(id)
            } else {
                applyCoverFrame()
            }
        }
        guard hasFrameOutset, let parent = parentNode else { return }
        if presenter?.applying == true {
            presenter?.owners.noteCoverDirty(parent.id)
        } else {
            syncAncestorsCover()
        }
    }

    /// The frame of a box drawn without reach. A grouped list's cell places the row it carries.
    func unreachedFrame(at place: GridPlace) -> CGRect {
        let lists = presenter?.groupedLists
        return lists?.carriesRows == true ? lists?.cellFrame(of: self, at: place) ?? place.drawn : place.drawn
    }

    /// Lays the arrangement UIKit holds in the box over its own box, which reach outsets and shifts (LLP 1123 D13,
    /// "A box that holds an owner"): UIKit resizes a subview with its superview's size and leaves it where it was
    /// as the bounds' origin moves.
    func fitArrangement() {
        #if os(iOS)
        if #available(iOS 27.1, *) { presenter?.arrangements.fitReachedBox(self) }
        #endif
    }

    /// Syncs an iframe's obscured insets against its enclosing owner controller's view (LLP 1123 D15).
    package func syncWebObscured() {
        guard web != nil, let controller = ViewPresentation.controller(for: self, layout: true),
              let owner = (controller as? any RouteSurface)?.surface ?? controller.viewIfLoaded else { return }
        writeObscured(in: owner, configuration: OwnerUpdateIOS.configuration(of: controller, view: owner, tabs: controller.tabBarController))
    }

    /// LLP 1123 D15: tell an iframe's guest how much of its web view lies in the unsafe area of its
    /// owner's view, `owner`, the view of the nearest controller above it, as UIKit gives that view
    /// (`ScrollInsetsIOS.band`), so WebKit keeps the page's fixed and sticky content clear of the bars
    /// and band its reach draws it under, as a web view pinned under them does, and the range that
    /// has moved through in the owner's `configuration` (`OwnerUpdateIOS.configuration`), which
    /// WebKit's small and large viewports take; WebKit gives the page its `env()`. Out of a window, or
    /// out of `owner`, nothing is written. Called as its reach and the band move.
    package func writeObscured(in owner: UIView, configuration: UInt64?) {
        guard let web, web.window != nil, web.isDescendant(of: owner), let presenter else { return }
        let b = owner.ordinaryBand.map { ScrollInsetsIOS.band(of: web, in: owner, insets: $0) }
            ?? ScrollInsetsIOS.band(of: web, in: owner)
        presenter.session?.webviews.obscure(self, top: b[0], left: b[3], bottom: b[2], right: b[1], configuration: configuration)
    }

    /// Its frame drawn past `place` by its own non-scrolling reach on the pixel grid, or `nil` when
    /// it has no own non-scrolling reach.
    private func ownReachedRect(at place: GridPlace) -> CGRect? {
        guard scrollView == nil, reach != .zero, surface == nil, let presenter else { return nil }
        if presenter.groupedLists?.carriesRows == true, presenter.groupedLists?.cellFrame(of: self, at: place) != nil { return nil }
        let r = reach, origin = presenter.gridOrigin(above: self)
        let outset = UIEdgeInsets(top: -r.top, left: -r.left, bottom: -r.bottom, right: -r.right)
        return PixelGrid.place(place.layout.inset(by: outset), in: origin, scale: presenter.gridScale(under: origin)).drawn
    }

    /// Its rectangle drawn past `place` by its own reach and ancestor cover in its parent's
    /// laid-out coordinates, or `nil` where neither applies.
    func reachedUnshiftedRect(at place: GridPlace) -> CGRect? {
        guard surface == nil, hasFrameOutset, let presenter else { return nil }
        if presenter.groupedLists?.carriesRows == true, presenter.groupedLists?.cellFrame(of: self, at: place) != nil { return nil }
        let base = place.drawn
        var rect = ownReachedRect(at: place) ?? base
        if cover != .zero {
            let c = cover, origin = presenter.gridOrigin(above: self)
            let outset = UIEdgeInsets(top: -c.top, left: -c.left, bottom: -c.bottom, right: -c.right)
            let covered = PixelGrid.place(place.layout.inset(by: outset), in: origin, scale: presenter.gridScale(under: origin)).drawn
            rect = rect.union(covered)
        }
        return rect != base ? rect : nil
    }

    /// Its frame drawn past `place` by its own reach and ancestor cover in its superview's UIKit
    /// coordinates, and the `laidOutOrigin` inside `bounds` where `laidOutBox` sits (keeping
    /// `bounds.origin == .zero`). `nil` where neither reach nor cover extends past `place`.
    func reached(_ place: GridPlace) -> (frame: CGRect, origin: CGPoint)? {
        guard let rect = reachedUnshiftedRect(at: place) else { return nil }
        let base = place.drawn
        let shift = parentLaidOutOrigin
        let framed = shift == .zero ? rect : rect.offsetBy(dx: shift.x, dy: shift.y)
        return (framed, CGPoint(x: base.minX - rect.minX, y: base.minY - rect.minY))
    }
}

extension Presenter {
    /// Gives the box `id` its reach (LLP 1123 D13), each edge's distance past its laid-out border box: a
    /// scroller's grows its scroll view, another's its own view, a flat box first taking a view to be
    /// drawn past its box. The runtime's `reach` and `holderReach` ops supply it, and a scroller's comes with its
    /// terms (`OwnerBlocks.applyReach`).
    package func setReach(_ id: UInt32, _ reach: UIEdgeInsets) {
        if flats.isFlat(id), reach != .zero {
            flats.promote(id)
            flats.flush()
        }
        views[id]?.setReach(reach)
    }
}
#endif
