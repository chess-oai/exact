#if os(iOS) || os(tvOS)
import UIKit

extension UIEdgeInsets {
    /// Each side with `other`'s added.
    func adding(_ other: UIEdgeInsets) -> UIEdgeInsets {
        UIEdgeInsets(top: top + other.top, left: left + other.left, bottom: bottom + other.bottom, right: right + other.right)
    }
    /// Each side less `other`'s.
    func less(_ other: UIEdgeInsets) -> UIEdgeInsets {
        UIEdgeInsets(top: top - other.top, left: left - other.left, bottom: bottom - other.bottom, right: right - other.right)
    }
}

/// A bordered scroller's scroll view at its padding box (expo/exact#1947).
///
/// CSS's scrollport is the padding box ([CSS Overflow 3 §2](https://drafts.csswg.org/css-overflow-3/#scrollport)).
/// A node's own scroll view with a border, no reach and no default-surface glass sits there: its bounds clip a square
/// inner edge and its layer's one radius a circular one, so no mask moves with its layer as it scrolls, which costs a
/// frame on a 120 Hz iPad at a bounce. The node paints the border outside it. Its content view's bounds origin takes
/// the start borders (`ScrollView.portInset`), so a child stays where layout put it in the node's border box and a CSS
/// offset shows the same content; the content size loses both borders on each axis, so the range is unchanged.
/// Anything else keeps the scroll view at the border box with the padding edge as a mask
/// (`ScrollView.clip(toPaddingEdge:inset:)`), as before: reach, glass, a lent backend, a grouped or windowed list, a node
/// that draws its own content, and two configurations whose D14 terms the host cannot place against the padding box,
/// a scroller with its own bars, whose reservations merge its bars' depth with an outer one, and one with an additive
/// reservation over a live band.
extension NodeView {
    /// Its border's widths in whole device pixels, as it paints them (`devicePixels`).
    var scrollBorderWidths: UIEdgeInsets {
        let uniform = number("border_width")
        return UIEdgeInsets(top: devicePixels(number("border_width_top", uniform)), left: devicePixels(number("border_width_left", uniform)),
                            bottom: devicePixels(number("border_width_bottom", uniform)), right: devicePixels(number("border_width_right", uniform)))
    }

    /// The borders its own scroll view's frame leaves out with `reach`: its border's widths in padding-box mode, none
    /// otherwise. The mode holds whole, on every side or none, and only for a box whose scroll view holds all it clips
    /// (`scrollHoldsContent`), so the node itself clips nothing (`clipsItself`). It follows the box's configuration, not
    /// a keyboard or a scroll, so an interaction never moves the scroll view between the two.
    func paddingBoxInset(reach: UIEdgeInsets) -> UIEdgeInsets {
        #if os(iOS)
        guard scroll != nil, scrollHoldsContent, extras?.nativeScrollView == nil, reach == .zero,
              !(materialView != nil && defaultSurfaceRadius != nil), presenter?.collections.owns(id) != true,
              scrollportHolder?.subviews.isEmpty != false,
              extras?.scrollTerms?.bandExtra.contains(where: { $0 != nil }) != true else { return .zero }
        return scrollBorderWidths
        #else
        return .zero
        #endif
    }

    /// The borders inside its scroll view's frame, in whole device pixels: all of them on a scroll view at the border
    /// box, none at the padding box. A reader that measures the port from the scroll view's bounds takes these off.
    var portBorder: UIEdgeInsets {
        let inside = scrollBorderWidths.less((scrollView as? ScrollView)?.portInset ?? .zero)
        return UIEdgeInsets(top: max(0, inside.top), left: max(0, inside.left), bottom: max(0, inside.bottom), right: max(0, inside.right))
    }

    /// Its scroll view's port and clip are settled now, or, inside a batch, once the batch's frames and reaches stand
    /// (`Presenter.flushScrollFits`), before reveal, hit testing or the metrics read them: a frame, a border, a
    /// reach, a material or a list's snapshot can move the scroll view between its border box and its padding box,
    /// and the padding edge's radius follows the box's size.
    package func scrollPortChanged() {
        guard scroll != nil, let presenter else { return }
        if presenter.applying { presenter.scrollPortOwed.insert(id) } else { syncScrollCorner(settling: true) }
    }

    /// Puts its scroll view at the padding box or back at the border box as the mode or the borders change, with CSS's
    /// offsets kept at rest and the content's place on screen kept during a drag, a fling or an animation. The range
    /// stays valid between the writes, so UIKit clamps no offset on the way: a frame that grows takes its content's
    /// growth first. While the batch owes it a placement (`scrollFrameDeferred`), the port waits for the batch's end,
    /// where it settles (`settling`) on the frames the batch's writers left, as outside a batch, even where the owner
    /// loop stopped at its cap with writes still owed.
    func syncScrollPort(_ sv: ScrollView, settling: Bool = false) {
        let port = paddingBoxInset(reach: scrollOutset)
        guard sv.portInset != port else { return }
        guard !scrollFrameDeferred || settling || presenter?.applying != true else { presenter?.scrollPortOwed.insert(id); return }
        let before = sv.contentOffset, origin = Self.scrollScreenOrigin(sv)
        let top = before.y + scrollTopInset(sv), left = before.x + scrollLeftInset(sv)
        let free = sv.activeScrollAxes(under: sv.adjustedContentInset)
        moveOrPlace {
            sv.suppressingRewrite {
                sv.portInset = port
                let next = scrollFrame
                let grows = CGSize(width: max(0, next.width - sv.frame.width), height: max(0, next.height - sv.frame.height))
                if grows != .zero {
                    sv.contentSize = CGSize(width: sv.contentSize.width + grows.width, height: sv.contentSize.height + grows.height)
                }
                // The frame can take the scroll view into a safe-area band or out of one, and UIKit moves the offset by
                // the band it adds to the insets: the offset holds through the frame, and D14's writer takes the band back
                // at once until it writes again, so the offset and CSS's position agree throughout
                let adjusted = sv.adjustedContentInset
                sv.holdsOffset = true
                placeScrollFrame(sv, next)
                sv.holdsOffset = false
                ScrollInsetsIOS.holdAdjusted(sv, at: adjusted)
                syncKeyboardFloor()
                fitScroll()
                sv.holdPaddingClip()
            }
            restoreScrollOffset(sv, top: top, left: left, beforeOffset: before, beforeScreenOrigin: origin, free: free)
        }
        // D14's insets are written against the new frame (`ScrollTerms.atPaddingBox`)
        if sv.writtenWhole, sv.rewriteSuppressionDepth == 0 { sv.rewrite?() }
        // The node's own clip follows (`clipsItself`); a layout transition's surface that took it over keeps it.
        if surface?.clippedSelf != true, clipsToBounds != clipsItself { syncShadowClip() }
    }

    /// `terms` against its scroll view's frame with `reach` (`ScrollTerms.atPaddingBox`).
    func portTerms(_ terms: ScrollTerms, reach: UIEdgeInsets) -> ScrollTerms {
        terms.atPaddingBox(paddingBoxInset(reach: reach))
    }

    /// Takes the keyboard toolbar's term out of its content's least height (`scrollFloor`) against its scroll view's
    /// frame, as the writer insets it (LLP 1123 D7, `overlays-content`): so short content rises only by what the toolbar
    /// covers of it. Whether it changed, for the caller to fit the content.
    @discardableResult
    func syncKeyboardFloor() -> Bool {
        let terms = presenter?.keyboardPolicy == "overlays-content" ? extras?.scrollTerms : nil
        let keyboard = terms.map { portTerms($0, reach: scrollOutset).keyboard[2] } ?? 0
        guard (extras?.keyboardInset ?? 0) != keyboard else { return false }
        more.keyboardInset = keyboard
        return true
    }

    /// Before a writer places `sv`: where the move also takes it onto or off its padding box, the port moves first and
    /// places the frame itself (`syncScrollPort`), keeping the range and the offset through its writes. Whether it
    /// moved, so a frame read before is read again.
    @discardableResult
    func movePortFirst(_ sv: UIScrollView) -> Bool {
        guard let view = sv as? ScrollView, view === scroll, view.portInset != paddingBoxInset(reach: scrollOutset) else { return false }
        syncScrollPort(view, settling: true)
        return true
    }

    /// The child's laid-out frame in its scroll view's content coordinates: the node's, less the start borders a
    /// scroll view at the padding box leaves out. Zoom places and measures the child with it (`ScrollZoomIOS.swift`).
    func scrollContentFrame(_ child: NodeView) -> CGRect {
        let inset = scroll?.portInset ?? .zero
        return child.laidOutFrame.offsetBy(dx: -inset.left, dy: -inset.top)
    }
}

extension ScrollTerms {
    /// These terms against a scroll view whose frame leaves `border` out, at its node's padding box. The kernel measures
    /// a keyboard's overlap, a carried depth and a reservation from the box's border edge; the scroll view's insets
    /// count from its own edge, a border further in, so each loses that border, down to none. A scroller whose
    /// reservations the host cannot place this way, one with its own bars or an additive reservation, stays at the
    /// border box (`NodeView.paddingBoxInset`).
    func atPaddingBox(_ border: UIEdgeInsets) -> ScrollTerms {
        guard border != .zero else { return self }
        let b = ScrollInsetsIOS.edges(border)
        var terms = self
        for e in 0..<4 where b[e] > 0 {
            terms.keyboard[e] = max(0, keyboard[e] - b[e])
            terms.carried[e] = carried[e].map { max(0, $0 - b[e]) }
            terms.reserved[e] = reserved[e].map { max(0, $0 - b[e]) }
        }
        return terms
    }
}

extension ScrollView {
    /// Where its border strip, outside its frame at the padding box, takes a touch: it is the scroll view's, as it is
    /// when the scroll view lies under the border, so a pan that starts on it moves the scroller. The node's walk asks
    /// it at the scroll view's place among its subviews, so a sibling over it still wins.
    func portContains(_ point: CGPoint) -> Bool {
        bounds.inset(by: UIEdgeInsets(top: -portInset.top, left: -portInset.left, bottom: -portInset.bottom, right: -portInset.right)).contains(point)
    }

    /// Whether a touch at `point` (in its own coordinates) may reach its children: inside its padding edge, which is a
    /// layout transition's or the edge's mask where one cuts it, else its bounds and its layer's corner.
    func reachesContent(at point: CGPoint) -> Bool {
        if let mask = layer.mask as? CAShapeLayer, let path = mask.path {
            return path.contains(CGPoint(x: point.x - mask.frame.minX, y: point.y - mask.frame.minY))
        }
        guard portInset != .zero else { return true }
        guard bounds.contains(point) else { return false }
        let r = layer.cornerRadius
        guard r > 0 else { return true }
        let b = bounds, corners = layer.maskedCorners
        let centres: [(CACornerMask, CGPoint)] = [
            (.layerMinXMinYCorner, CGPoint(x: b.minX + r, y: b.minY + r)), (.layerMaxXMinYCorner, CGPoint(x: b.maxX - r, y: b.minY + r)),
            (.layerMaxXMaxYCorner, CGPoint(x: b.maxX - r, y: b.maxY - r)), (.layerMinXMaxYCorner, CGPoint(x: b.minX + r, y: b.maxY - r)),
        ]
        for (corner, c) in centres where corners.contains(corner) {
            let outX = corner == .layerMinXMinYCorner || corner == .layerMinXMaxYCorner ? point.x < c.x : point.x > c.x
            let outY = corner == .layerMinXMinYCorner || corner == .layerMaxXMinYCorner ? point.y < c.y : point.y > c.y
            if outX, outY, hypot(point.x - c.x, point.y - c.y) > r { return false }
        }
        return true
    }
}
#endif
