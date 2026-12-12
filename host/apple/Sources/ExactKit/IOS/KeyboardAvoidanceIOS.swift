// @ref LLP 1116.003 D2.1 — a focused field stays above the keyboard, as in
// a UIKit table or a SwiftUI `Form`. What is shown is the field, or in a
// grouped list its row's cell where the port can hold all of it. Where the
// keys and bars leave that wholly in view, nothing moves. Where they cover
// it, the nearest scroller (a `scroll`, a list, a grouped list's collection
// view) moves by the least that shows it: a field with up to eight points of
// air, a cell flush with the keys or the bar, as UIKit's list shows it. This
// runs in the keyboard's own animation (Presenter.refitKeyboard), on focus,
// on every keyboard frame and after each edit of a single-line field. A tab
// container keeps the screen's height under the keys, so its floating tab
// bar is covered by them as UIKit's is, never riding above them over the
// field. Under `resizes-content`, the editing route's layout block ends at
// the keyboard; an ordinary page resizes its viewport instead.
//
// @ref LLP 1116.008 D8 — and above content pinned over the scroller's bottom
// edge (an absolute bar riding the keyboard): what a pinned bar hides of the
// port is not the field's to be shown in, as a UIKit table whose bottom inset
// takes in its toolbar scrolls the field above it.
#if os(iOS) || os(tvOS)
import UIKit

extension Presenter {
    /// Scroll a node into the part of the viewport the keyboard leaves —
    /// the browser's rule for a focused field — through every scroll
    /// container above it, each moving only as far as it must, never past
    /// its edges. Animated by whatever animation block this runs inside.
    /// With `rect`, in the node's space, only that part of it is shown.
    func reveal(_ node: NodeView?, rect: CGRect? = nil) {
        guard let node, node.window != nil else { return }
        if surface(containing: node)?.kind == .popover { menus.rehostPopovers() }
        var visited: Set<ObjectIdentifier> = []
        var v: UIView? = node.superview
        while let cur = v {
            // A scroller only: the first check of a class against a protocol searches every conformance loaded
            var target = (cur as? UIScrollView).flatMap { $0 is ScrollView || $0 is GroupedScroller ? $0 : nil }
            if let waiting = cur as? NodeView, waiting.scrollDormant { waiting.needScroll(); target = waiting.scrollView }
            if let sv = target {
                visited.insert(ObjectIdentifier(sv))
                // Skip revealing while an active drag, fling, animation, or zoom moves this scroller (a still touch without panning still reveals)
                let active: Bool = {
                    if sv.isDragging || sv.isDecelerating || sv.isZooming || sv.isZoomBouncing { return true }
                    if #available(iOS 17.4, tvOS 17.4, *) { return sv.isScrollAnimating || sv.isZoomAnimating }
                    return false
                }()
                if !active {
                    // A grouped list's collection view puts back the offset it
                    // had in the layout that follows a change of its size or
                    // insets (`_restoreOrAdjustContentOffset…`), and the bar's
                    // large title collapsing as it scrolls is one: it went back
                    // to its top under the keys. Each pass lays the window out,
                    // so the next one sees what that restored, until it holds;
                    // and the rows of the cells it brought in are carried there
                    // (a cell kept from before the keys came up showed empty).
                    for _ in 0..<(sv is GroupedScroller ? 3 : 1) {
                        let moved: Bool
                        if sv.writerHolds, let owner = scrollingNode(of: sv) {
                            moved = showWriterHeld(node, rect: rect, in: sv, owner: owner)
                        } else {
                            moved = show(node, rect: rect, in: sv, covered: pinnedCover(over: sv, field: node))
                        }
                        guard moved else { break }
                        guard sv is GroupedScroller else { continue }
                        carryRows(laying: sv)
                        sv.window?.layoutIfNeeded()
                        carryRows(laying: sv)
                    }
                }
            }
            v = cur.superview
        }
        pinnedRoom.releaseWriterHeld(except: visited)
    }

    /// Show the caret of the text area being typed into through every
    /// scroller above it, as a browser does after an edit (UIKit and SwiftUI
    /// leave a growing text area's new line under the keys). A browser does
    /// so after the edit's `input` handlers run, so a handler that moved the
    /// focus or hid the text area leaves nothing to show.
    func revealCaret(of node: NodeView) {
        guard let text = node.textArea, editor === node,
              !sequence(first: text as UIView, next: \.superview).contains(where: \.isHidden),
              let end = text.selectedTextRange?.end else { return }
        let caret = text.caretRect(for: end)
        guard !caret.isNull, !caret.isInfinite else { return }
        // Keep the caret within what the text view shows: it scrolls itself
        // to the caret only later, and a large font's caret can be taller
        // than a short text area
        let shown = text.bounds, height = min(caret.height, shown.height)
        let y = min(max(caret.minY, shown.minY), shown.maxY - height)
        reveal(node, rect: text.convert(CGRect(x: caret.minX, y: y, width: caret.width, height: height), to: node))
    }

    /// The colour the content above the keyboard goes on with
    /// below it (ExactView `paintUnderKeys`): the background of the scroller
    /// there (a grouped list's), or the nearest painted box above it (a
    /// route's backdrop), never a row's own. Nil where nothing is painted.
    package func bottomEdgeColor() -> UIColor? {
        var b = viewport.bounds.inset(by: pageMargins)
        if let top = keyboardTop, let window = viewport.window {
            let edge = viewport.convert(CGPoint(x: 0, y: top), from: window).y
            b.size.height = max(0, min(b.maxY, edge) - b.minY)
        }
        let host = documentHost
        guard b.height > 1, let hit = host.hitTest(host.convert(CGPoint(x: b.midX, y: b.maxY - 1), from: viewport), with: nil) else { return nil }
        let chain = Array(sequence(first: hit, next: { $0 === host ? nil : $0.superview }))
        let from = chain.firstIndex { $0 is UIScrollView } ?? 0
        return chain[from...].lazy.compactMap { v in
            v.backgroundColor.flatMap { $0.resolvedColor(with: v.traitCollection).cgColor.alpha > 0.99 ? $0 : nil }
        }.first
    }

    /// Whether the keyboard is currently shown for an editor in this session, including an undocked
    /// keyboard or an embedded session view positioned clear of a docked keyboard (LLP 1123 D7).
    var keyboardShownForEditor: Bool {
        if keyboardTop != nil { return true }
        #if os(iOS)
        return hasKeyboardEditor && keyboardSampler?.sample != nil
        #else
        return false
        #endif
    }

    /// Reconciles writer-held reveal rooms against the current editor so blur, focus transfer to
    /// another scroller, header search, or a native input releases rooms left behind.
    func reconcileWriterHeldPinnedRoom() {
        let active: NodeView? = keyboardEditor.flatMap { native in
            editor.flatMap { native === $0.headerField ? nil : $0 }
        }
        pinnedRoom.releaseWriterHeld(notContaining: active)
    }

    /// How much of the bottom of `sv`'s port content pinned over it hides, in `sv`'s local points:
    /// the tallest box that is painted over the scroller (a later sibling of it or of one of its
    /// ancestors, `position: absolute` or `fixed`, or lifted in a `FixedHolder`), spans most of its
    /// width and rests on its bottom edge. Where a bar rides the keyboard's top over the scroller,
    /// the focused field is shown above the bar, not under it (book-club's Add button over its
    /// Author field). A box the field sits in is not a cover for it.
    func pinnedCover(over sv: UIScrollView, field node: NodeView, portInsets: UIEdgeInsets? = nil) -> CGFloat {
        guard let window = sv.window else { return 0 }
        let owner = scrollingNode(of: sv)
        let bounds = sv.pageBounds
        let insets = portInsets ?? owner?.scrollPortInsets(sv) ?? sv.implicitPortInsets
        let localPort = CGRect(
            x: min(bounds.minX + insets.left, bounds.maxX),
            y: min(bounds.minY + insets.top, bounds.maxY),
            width: max(0, bounds.width - insets.left - insets.right),
            height: max(0, bounds.height - insets.top - insets.bottom)
        )
        guard localPort.height > 1, localPort.width > 1 else { return 0 }
        let port = sv.convert(localPort, to: window)
        guard port.height > 1, port.width > 1 else { return 0 }
        var top = port.maxY
        func consider(_ box: NodeView) {
            guard !box.isHidden, box.alpha > 0.01, !box.drawnBySurface, box !== sv, box.window === window, !node.isDescendant(of: box),
                  box.style["pointer_events"]?.string != "none" else { return }
            let frame = box.convert(box.laidOutBox, to: window)
            let across = min(frame.maxX, port.maxX) - max(frame.minX, port.minX)
            guard across >= port.width * 0.5, frame.maxY >= port.maxY - 40, frame.minY < port.maxY - 1,
                  frame.minY >= port.minY + port.height * 0.4 else { return }
            top = min(top, frame.minY)
        }
        var child: UIView = sv, up = sv.superview
        while let parent = up {
            if let at = parent.subviews.firstIndex(of: child) {
                for case let sibling as NodeView in parent.subviews[(at + 1)...]
                    where sibling.layoutPosition == "absolute" || sibling.layoutPosition == "fixed" {
                    consider(sibling)
                }
                for case let holder as FixedHolder in parent.subviews where holder !== child && fixedOverlay.covers(sv, via: holder) {
                    for case let fixed as NodeView in holder.subviews { consider(fixed) }
                }
                // And those lifted over the tab container, after it (LLP 1083.000 D4)
                navigation.lifted?.absoluteNodes(after: child, in: parent).forEach(consider)
            }
            child = parent
            up = parent.superview
        }
        if inDocument(sv), fixedOverlay.viewportHolder.window === window {
            for case let fixed as NodeView in fixedOverlay.viewportHolder.subviews { consider(fixed) }
        }
        guard top < port.maxY else { return 0 }
        let localTop = sv.convert(CGPoint(x: port.midX, y: top), from: window).y
        return max(0, localPort.maxY - localTop)
    }

    /// A grouped list laid out at its offset and the rows of its cells
    /// carried into them: put in place, not slid there by the animation
    /// this may run inside, which moves only the list's offset.
    func carryRows(laying list: UIScrollView) {
        UIView.performWithoutAnimation {
            list.layoutIfNeeded()
            groupedLists?.sync(changed: [])
        }
    }

    /// Scroll `sv` by the least that shows the node (or `rect` in it), or
    /// its row's cell (`shown`), unless that is shown whole already; whether
    /// it moved.
    private func show(_ node: NodeView, rect: CGRect? = nil, in sv: UIScrollView, covered: CGFloat = 0) -> Bool {
        let owner = scrollingNode(of: sv)
        var visible = sv.pageBounds.inset(by: owner?.scrollPortInsets(sv) ?? sv.implicitPortInsets)
        visible.size.height = max(0, visible.height - covered)
        let (field, cell) = shown(node, rect: rect, in: sv, fitting: visible.height)
        let air: CGFloat = !cell && field.height <= visible.height + 0.5 ? min(8, max(0, (visible.height - field.height) / 2)) : 0
        let r = Self.aired(field, in: visible, air: air, scale: sv.traitCollection.displayScale)
        var o = sv.contentOffset
        if visible.height > 0 {
            o.y += Self.revealShift(lo: r.minY, hi: r.maxY, visLo: visible.minY, visHi: visible.maxY)
        }
        if visible.width > 0, !editingFitsHorizontally(node, rect: rect, in: sv, visible: visible, scale: sv.traitCollection.displayScale) {
            o.x += Self.revealShift(lo: r.minX, hi: r.maxX, visLo: visible.minX, visHi: visible.maxX)
        }
        // A field at the end of the content, under a bar pinned over it, has no
        // offset that shows it above the bar: the scroller takes room below
        // its content for as long as the keyboard is up (`PinnedRoom`), and
        // none once it is down (a field still focused as it goes, revealed
        // again after the room was given back, would keep that room at rest).
        if covered > 0, keyboardTop != nil {
            let high = sv.contentSize.height + sv.adjustedContentInset.bottom - sv.bounds.height
            if o.y > high + 0.5 { pinnedRoom.grow(sv, by: o.y - high) }
        }
        // Undocked search keyboards obstruct a rectangle. Reveal a covered caret
        // without adding bottom clearance to any scrollport.
        if let floating = navigation.floatingSearchKeyboard(in: sv), floating.intersects(field), visible.intersects(floating) {
            let above = field.maxY - floating.minY + 8, below = floating.maxY - field.minY + 8
            let left = field.maxX - floating.minX + 8, right = floating.maxX - field.minX + 8
            let candidates = [
                CGPoint(x: o.x, y: o.y + above), CGPoint(x: o.x, y: o.y - below),
                CGPoint(x: o.x + left, y: o.y), CGPoint(x: o.x - right, y: o.y),
            ].map { PixelGrid.offset($0, in: sv) }.filter {
                !floating.intersects(field.offsetBy(dx: sv.contentOffset.x - $0.x, dy: sv.contentOffset.y - $0.y))
            }
            o = candidates.min { hypot($0.x - o.x, $0.y - o.y) < hypot($1.x - o.x, $1.y - o.y) } ?? o
        }
        return scrollTo(o, in: sv)
    }

    /// Writer-held reveal (LLP 1123 D7, D14 "The pinned depth", "The writer"): aligns within the
    /// scrollport less D14's insets without the previous reveal room, raising its bottom edge to
    /// the kernel's pinned depth while the keyboard is shown (falling back to a settled frame
    /// sample when the kernel reports `nil` on a vertical scroller). Replaces the held room from
    /// the clamped base start and raw base upper bound before scrolling, granting no extra range
    /// when no placement within those bounds shows the target.
    private func showWriterHeld(_ node: NodeView, rect: CGRect?, in sv: UIScrollView, owner: NodeView) -> Bool {
        let previousRoom = owner.extras?.pinnedRoom ?? 0
        let basePort = owner.scrollPortInsets(sv)
        let minY = -sv.adjustedContentInset.top
        let rawMaxY = sv.contentSize.height + (sv.adjustedContentInset.bottom - previousRoom) - sv.bounds.height
        let clampedMaxY = max(minY, rawMaxY)
        let startY = min(max(sv.contentOffset.y, minY), clampedMaxY)
        let minX = -sv.adjustedContentInset.left
        let clampedMaxX = max(minX, sv.contentSize.width + sv.adjustedContentInset.right - sv.bounds.width)
        let startX = min(max(sv.contentOffset.x, minX), clampedMaxX)
        var baseBounds = sv.pageBounds
        baseBounds.origin.x += startX - sv.contentOffset.x
        baseBounds.origin.y += startY - sv.contentOffset.y

        let visibleLeft = baseBounds.minX + basePort.left
        let visibleRight = baseBounds.maxX - basePort.right
        let visibleTop = baseBounds.minY + basePort.top
        let baseBottom = baseBounds.maxY - basePort.bottom
        let borderBottom = owner.portBorder.bottom
        let keyboardShown = keyboardShownForEditor
        let raisedBottom: CGFloat
        if keyboardShown {
            if let depth = owner.extras?.scrollTerms?.pinnedDepth {
                raisedBottom = depth > 0 ? min(baseBottom, baseBounds.maxY - borderBottom - depth) : baseBottom
            } else if (sv as? ScrollView)?.scrollsY ?? (sv is GroupedScroller || owner.scrollsVertically) {
                let cover = pinnedCover(over: sv, field: node, portInsets: basePort)
                raisedBottom = cover > 0 ? baseBottom - cover : baseBottom
            } else {
                raisedBottom = baseBottom
            }
        } else {
            raisedBottom = baseBottom
        }
        let raisedByPinned = raisedBottom < baseBottom - 0.001
        let visible = CGRect(
            x: min(visibleLeft, baseBounds.maxX),
            y: min(visibleTop, baseBounds.maxY),
            width: max(0, visibleRight - visibleLeft),
            height: max(0, raisedBottom - visibleTop)
        )

        let (field, cell) = shown(node, rect: rect, in: sv, fitting: visible.height)
        let canFitTarget = visible.width > 0 && visible.height > 0 && field.height <= visible.height + 0.5
        let air: CGFloat = canFitTarget && !cell ? min(8, max(0, (visible.height - field.height) / 2)) : 0
        let scale = max(1, sv.traitCollection.displayScale)
        let r = Self.aired(field, in: visible, air: air, scale: scale)

        var o = CGPoint(x: startX, y: startY)
        if visible.height > 0 {
            o.y += Self.revealShift(lo: r.minY, hi: r.maxY, visLo: visible.minY, visHi: visible.maxY)
        }
        if visible.width > 0, !editingFitsHorizontally(node, rect: rect, in: sv, visible: visible, scale: scale) {
            o.x += Self.revealShift(lo: r.minX, hi: r.maxX, visLo: visible.minX, visHi: visible.maxX)
        }

        let canGrantRoom = keyboardShown && canFitTarget && raisedByPinned
        let oBase = CGPoint(
            x: PixelGrid.clamp(o.x, minX, clampedMaxX, scale: scale),
            y: canGrantRoom ? max(PixelGrid.round(o.y, scale: scale), minY) : PixelGrid.clamp(o.y, minY, clampedMaxY, scale: scale)
        )
        var floatingUnresolved = false
        if let rawFloating = navigation.floatingSearchKeyboard(in: sv) {
            let floatingMaxY = max(clampedMaxY, oBase.y)
            let clampFloating = { (p: CGPoint) -> CGPoint in
                CGPoint(
                    x: PixelGrid.clamp(p.x, minX, clampedMaxX, scale: scale),
                    y: PixelGrid.clamp(p.y, minY, floatingMaxY, scale: scale)
                )
            }
            let floatingAt = { (cand: CGPoint) in
                rawFloating.offsetBy(dx: cand.x - sv.contentOffset.x, dy: cand.y - sv.contentOffset.y)
            }
            let visibleAt = { (cand: CGPoint) in
                visible.offsetBy(dx: cand.x - startX, dy: cand.y - startY)
            }
            let floatingAtO = floatingAt(oBase)
            let visAtO = visibleAt(oBase)
            if floatingAtO.intersects(field), visAtO.intersects(floatingAtO) {
                let above = field.maxY - floatingAtO.minY + 8, below = floatingAtO.maxY - field.minY + 8
                let left = field.maxX - floatingAtO.minX + 8, right = floatingAtO.maxX - field.minX + 8
                let candidates = [
                    CGPoint(x: oBase.x, y: oBase.y + above), CGPoint(x: oBase.x, y: oBase.y - below),
                    CGPoint(x: oBase.x + left, y: oBase.y), CGPoint(x: oBase.x - right, y: oBase.y),
                ].map(clampFloating).filter { cand in
                    let vis = visibleAt(cand)
                    let horizOK = field.width <= vis.width + 0.5
                        ? (field.minX >= vis.minX - 0.5 && field.maxX <= vis.maxX + 0.5)
                        : (field.maxX > vis.minX && field.minX < vis.maxX)
                    return !floatingAt(cand).intersects(field)
                        && field.minY >= vis.minY - 0.5 && field.maxY <= vis.maxY + 0.5
                        && horizOK
                }
                if let best = candidates.min(by: { hypot($0.x - oBase.x, $0.y - oBase.y) < hypot($1.x - oBase.x, $1.y - oBase.y) }) {
                    o = best
                } else {
                    o = oBase
                    floatingUnresolved = true
                }
            }
        }

        let neededRoom: CGFloat = (canGrantRoom && !floatingUnresolved && o.y > clampedMaxY + 0.5)
            ? max(0, o.y - rawMaxY)
            : 0
        let before = sv.contentOffset
        pinnedRoom.set(sv, to: neededRoom)
        let scrolled = scrollTo(o, in: sv)
        return scrolled || abs(sv.contentOffset.y - before.y) > 0.5 || abs(sv.contentOffset.x - before.x) > 0.5
    }

    private func scrollTo(_ target: CGPoint, in sv: UIScrollView) -> Bool {
        let insets = sv.adjustedContentInset
        guard abs(target.y - sv.contentOffset.y) > 0.5 || abs(target.x - sv.contentOffset.x) > 0.5 else { return false }
        let o = PixelGrid.offset(target, in: sv)
        guard !PixelGrid.same(o, sv.contentOffset, in: sv) else { return false }
        ScrollView.writingOffset { sv.contentOffset = o }
        // The bar's large title collapsing as the list scrolls changes its
        // insets inside this assignment, and UIKit moves the offset on by the
        // title's height to keep the content still: past the least scroll,
        // with the field shown, so no later pass takes it back. The offset
        // asked for, within the new insets, is the least.
        if sv.adjustedContentInset != insets {
            let held = PixelGrid.offset(o, in: sv)
            if !PixelGrid.same(held, sv.contentOffset, in: sv) { ScrollView.writingOffset { sv.contentOffset = held } }
        }
        return true
    }

    /// What a reveal shows of the node (or `rect` in it), in `sv`'s content
    /// space, and whether it is a cell: in a grouped list the cell of its
    /// row, UIKit's unit, where a port of `height` can hold all of it, so a
    /// hint in the row comes with the field; else the node.
    private func shown(_ node: NodeView, rect: CGRect?, in sv: UIScrollView, fitting height: CGFloat) -> (CGRect, cell: Bool) {
        let own = node.convert(rect ?? node.bounds, to: sv)
        guard rect == nil, sv is UICollectionView,
              let cell = sequence(first: node as UIView, next: \.superview).first(where: { $0.superview === sv }) as? UICollectionViewCell,
              cell.frame.height <= height + 0.5
        else { return (own, false) }
        return (own.union(cell.frame), true)
    }

    /// Whether `node`'s editing area (excluding trailing field chrome/padding) already fits inside
    /// `visible` horizontally, so bottom-keyboard avoidance keeps `contentOffset.x` unchanged (#3514).
    private func editingFitsHorizontally(_ node: NodeView, rect: CGRect?, in sv: UIScrollView, visible: CGRect, scale: CGFloat) -> Bool {
        guard rect == nil, visible.width > 0 else { return false }
        let slack = 0.5 / max(1, scale)
        let box: CGRect
        if let field = node.field {
            box = field.bounds.width > 0
                ? field.convert(field.editingRect(forBounds: field.bounds), to: sv)
                : node.convert(node.kernelContentBox ?? node.contentBox(), to: sv)
        } else if let textArea = node.textArea {
            box = textArea.bounds.width > 0
                ? textArea.convert(textArea.bounds.inset(by: textArea.textContainerInset), to: sv)
                : node.convert(node.kernelContentBox ?? node.contentBox(), to: sv)
            if let end = textArea.selectedTextRange?.end {
                let caret = textArea.caretRect(for: end)
                if !caret.isNull, !caret.isInfinite {
                    let caretInSV = textArea.convert(caret, to: sv)
                    if caretInSV.minX < visible.minX - slack || caretInSV.maxX > visible.maxX + slack { return false }
                }
            }
        } else {
            return false
        }
        guard box.width > 0 else { return false }
        return box.minX >= visible.minX - slack && box.maxX <= visible.maxX + slack
    }

    /// `target` as it is where `visible` shows it whole, to half a device
    /// pixel, so the scroller does not move, as a UIKit table or a SwiftUI
    /// `Form` does not; else with `air` above and below it.
    private static func aired(_ target: CGRect, in visible: CGRect, air: CGFloat, scale: CGFloat) -> CGRect {
        let slack = 0.5 / max(1, scale)
        let whole = target.minY >= visible.minY - slack && target.maxY <= visible.maxY + slack
        return whole ? target : target.insetBy(dx: 0, dy: -air)
    }

    /// Scroll offset shift along one axis to bring `[lo, hi]` into `[visLo, visHi]`.
    /// When the target is larger than the port (`hi - lo > visHi - visLo`), aligns its far edge
    /// (`hi` to `visHi`), the fixed point of `UIScrollView.scrollRectToVisible`, so repeated reveal
    /// passes over a grouped list converge without alternating between top and bottom.
    private static func revealShift(lo: CGFloat, hi: CGFloat, visLo: CGFloat, visHi: CGFloat) -> CGFloat {
        if hi - lo > visHi - visLo { return hi - visHi }
        if hi > visHi { return hi - visHi }
        if lo < visLo { return lo - visLo }
        return 0
    }
}

/// The room below a scroller's content that lets a field at its end be shown
/// above content pinned over its bottom edge (LLP 1116.008 D8): what a hand-
/// built screen's bottom inset does for its toolbar. Taken as the field is
/// revealed and given back when the keyboard goes, never at rest. The active
/// scroll backend keeps this room alongside native content padding.
package final class PinnedRoom {
    private struct Grown {
        weak var scroll: UIScrollView?
        weak var node: NodeView?
        var added: CGFloat
        var writerHeld: Bool
        var implicitViewport: Bool
    }
    private var grown: [ObjectIdentifier: Grown] = [:]

    /// Transfers any pre-claim legacy reveal room on an implicit host viewport (`Presenter.viewport`,
    /// `RouteController.contentViewport`) into `ScrollView.implicitRevealRoom` before D14's writer
    /// snapshots `Baseline`, preventing leaked baseline insets or foreign writes on release.
    package func adoptImplicit(_ sv: UIScrollView, in owner: UIView) {
        let id = ObjectIdentifier(sv)
        guard sv.window != nil, sv.isDescendant(of: owner),
              let room = grown[id], !room.writerHeld, !sv.writerHolds,
              let scroll = sv as? ScrollView else { return }
        sv.contentInset.bottom -= room.added
        scroll.implicitRevealRoom += room.added
        grown[id] = Grown(scroll: sv, node: nil, added: scroll.implicitRevealRoom, writerHeld: true, implicitViewport: true)
    }

    /// Clears any reveal room tracked on an implicit host viewport when its keyboard overlap ends or
    /// its host disables viewport scrolling (`documentFixed`, policy change, teardown).
    package func clearImplicit(_ sv: UIScrollView) {
        let id = ObjectIdentifier(sv)
        if let room = grown[id], room.implicitViewport {
            grown.removeValue(forKey: id)
            if !room.writerHeld, !sv.writerHolds {
                sv.contentInset.bottom -= room.added
            }
        }
        if let scroll = sv as? ScrollView, scroll.implicitRevealRoom != 0 {
            scroll.implicitRevealRoom = 0
        }
    }

    /// `extra` more points below the content, on top of what it already took.
    /// Only its own share of the inset is added and taken back: a page band
    /// may change the rest meanwhile (LLP 1130 D3). A scroll view D14's writer
    /// holds takes it as a held term on its bottom edge, which the writer adds
    /// to the rest of its inset.
    func grow(_ sv: UIScrollView, by extra: CGFloat) {
        let id = ObjectIdentifier(sv)
        if sv.writerHolds {
            if let node = scrollingNode(of: sv) {
                guard node.extras?.scrollTerms != nil else { return }
                let oldRoom = node.extras?.pinnedRoom ?? 0
                let next = oldRoom + extra
                node.more.pinnedRoom = next
                guard node.writeTerms() else {
                    node.more.pinnedRoom = oldRoom
                    return
                }
                grown[id] = Grown(scroll: sv, node: node, added: next, writerHeld: true, implicitViewport: false)
                return
            }
            guard let scroll = sv as? ScrollView, scroll.window != nil, let rewrite = scroll.rewriteApplied else { return }
            let oldRoom = scroll.implicitRevealRoom
            let next = oldRoom + extra
            scroll.implicitRevealRoom = next
            guard rewrite() else {
                scroll.implicitRevealRoom = oldRoom
                return
            }
            grown[id] = Grown(scroll: sv, node: nil, added: next, writerHeld: true, implicitViewport: true)
            return
        }
        let ownerNode = scrollingNode(of: sv)
        var room = grown[id].flatMap { !$0.writerHeld ? $0 : nil }
            ?? Grown(scroll: sv, node: ownerNode, added: 0, writerHeld: false, implicitViewport: ownerNode == nil)
        room.added += extra
        grown[id] = room
        sv.contentInset.bottom += extra
    }

    /// Replaces the writer-held reveal room for `sv` (LLP 1123, "The writer"): writes the exact
    /// room needed for this reveal, or releases it at 0.
    func set(_ sv: UIScrollView, to amount: CGFloat) {
        let room = max(0, amount)
        let id = ObjectIdentifier(sv)
        if room <= 0.5 {
            let prev = grown.removeValue(forKey: id)
            if let node = scrollingNode(of: sv) ?? prev?.node, node.extras?.pinnedRoom != 0 {
                node.more.pinnedRoom = 0
                node.writeTerms()
            }
            return
        }
        guard let node = scrollingNode(of: sv), node.extras?.scrollTerms != nil else { return }
        let oldRoom = node.extras?.pinnedRoom ?? 0
        if abs(oldRoom - room) > 0.25 {
            node.more.pinnedRoom = room
            if !node.writeTerms() {
                node.more.pinnedRoom = oldRoom
                if oldRoom <= 0.5 { grown.removeValue(forKey: id) }
                return
            }
        }
        grown[id] = Grown(scroll: sv, node: node, added: room, writerHeld: true, implicitViewport: false)
    }

    /// Drops tracked reveal room when a scroll backend is detached, recycled, or released from terms,
    /// restoring any legacy direct `contentInset.bottom` contribution so detached backends never leak.
    func forget(_ sv: UIScrollView?, node: NodeView) {
        let targetID = sv.map(ObjectIdentifier.init)
        var remaining: [ObjectIdentifier: Grown] = [:]
        for (id, room) in grown {
            if id == targetID || room.node === node {
                if !room.writerHeld, let scroll = room.scroll {
                    scroll.contentInset.bottom -= room.added
                }
                continue
            }
            remaining[id] = room
        }
        grown = remaining
        if node.extras?.pinnedRoom != 0 { node.more.pinnedRoom = 0 }
    }

    /// Releases writer-held reveal rooms on scrollers not containing `node`.
    func releaseWriterHeld(notContaining node: NodeView?) {
        for (id, room) in grown {
            guard room.writerHeld else { continue }
            if let node, let sv = room.scroll, node.isDescendant(of: sv) { continue }
            grown.removeValue(forKey: id)
            if let owner = room.scroll.flatMap(scrollingNode(of:)) ?? room.node {
                if owner.extras?.pinnedRoom != 0 {
                    owner.more.pinnedRoom = 0
                    owner.writeTerms()
                }
            } else if let scroll = room.scroll as? ScrollView, scroll.implicitRevealRoom != 0 {
                scroll.implicitRevealRoom = 0
                if scroll.window != nil { _ = scroll.rewriteApplied?() } else { scroll.scheduleRewrite() }
            }
        }
    }

    /// Releases writer-held reveal rooms on scrollers no longer on the editor's reveal path.
    func releaseWriterHeld(except keep: Set<ObjectIdentifier> = []) {
        for (id, room) in grown where !keep.contains(id) {
            guard room.writerHeld else { continue }
            grown.removeValue(forKey: id)
            if let node = room.scroll.flatMap(scrollingNode(of:)) ?? room.node {
                if node.extras?.pinnedRoom != 0 {
                    node.more.pinnedRoom = 0
                    node.writeTerms()
                }
            } else if let scroll = room.scroll as? ScrollView, scroll.implicitRevealRoom != 0 {
                scroll.implicitRevealRoom = 0
                if scroll.window != nil { _ = scroll.rewriteApplied?() } else { scroll.scheduleRewrite() }
            }
        }
    }

    /// The keyboard went: each scroller keeps the inset it had, and an offset
    /// that was past its end goes back to it. When `writerHeld` is `false` (an
    /// undocked or non-overlapping keyboard is still shown for the editor),
    /// writer-held rooms stay intact while legacy non-writer rooms release.
    func release(writerHeld includeWriterHeld: Bool = true) {
        var kept: [ObjectIdentifier: Grown] = [:]
        for (id, room) in grown {
            if room.writerHeld {
                if !includeWriterHeld && !room.implicitViewport {
                    kept[id] = room
                    continue
                }
                if let node = room.scroll.flatMap(scrollingNode(of:)) ?? room.node {
                    if node.extras?.pinnedRoom != 0 {
                        node.more.pinnedRoom = 0
                        node.writeTerms()
                    }
                } else if let scroll = room.scroll as? ScrollView, scroll.implicitRevealRoom != 0 {
                    scroll.implicitRevealRoom = 0
                    if scroll.window != nil { _ = scroll.rewriteApplied?() } else { scroll.scheduleRewrite() }
                }
                continue
            }
            guard let sv = room.scroll, !sv.writerHolds else { continue }
            sv.contentInset.bottom -= room.added
            let high = max(-sv.adjustedContentInset.top, sv.contentSize.height + sv.adjustedContentInset.bottom - sv.bounds.height)
            if !sv.scrollsItself, sv.contentOffset.y > high {
                let target = PixelGrid.offset(CGPoint(x: sv.contentOffset.x, y: high), in: sv)
                if !PixelGrid.same(sv.contentOffset, target, in: sv) { ScrollView.writingOffset { sv.contentOffset = target } }
            }
        }
        grown = kept
    }

}

/// The node whose scroll view `sv` is.
private func scrollingNode(of sv: UIScrollView) -> NodeView? {
    (sv.superview as? NodeView).flatMap { $0.scrollView === sv ? $0 : nil }
}

// @ref LLP 1115.000 D9.1 — how a drag puts the keyboard away.
extension NodeView {
    /// What a drag on this node's scroller does to the keyboard: the authored
    /// `keyboardDismissMode`, else UIKit's documented default, `.none`, which
    /// leaves the keyboard up. The prop has no default row, so unsaid it is
    /// absent from the node's props.
    package var keyboardDismissal: UIScrollView.KeyboardDismissMode {
        switch props["keyboardDismissMode"] {
        case "interactive": .interactive
        case "on-drag": .onDrag
        case "interactive-with-accessory": .interactiveWithAccessory
        case "on-drag-with-accessory": .onDragWithAccessory
        default: .none
        }
    }
    /// Binds the node's scroller to it as its style gives it one, a grouped
    /// list's collection view too (`mount`): the binding writes its mode,
    /// now and as the prop commits (`KeyboardDrag.bind`).
    func bindKeyboardDismissal() {
        if let scroll = scrollView { KeyboardDrag.bind(scroll, to: self) }
    }
}

extension Presenter {
    /// Return with `enterkeyhint="next"`: the next field, shown as focus
    /// shows any (`reveal`). In a grouped list that is the list's own order,
    /// which its cells among a window's views are not, and a row scrolled
    /// away has no cell, its views hidden beneath the list: the list scrolls
    /// to that row, which carries it into a cell, and its field takes focus,
    /// as SwiftUI's focus moves through a `Form`. Past the list's last field
    /// the keyboard goes; outside a list, the window's next field.
    func focusNextField(after node: NodeView) -> Bool {
        guard let (_, owner, path) = Self.listCell(of: node), let rows = groupedLists?.rows(for: owner.id),
              rows.indices.contains(path.section), rows[path.section].indices.contains(path.item) else {
            return moveFocus(backward: false, fields: true)
        }
        // The fields after `node` in its own row, then each later row's.
        var candidates = Array(Self.fields(in: views[rows[path.section][path.item]]).drop { $0 !== node }.dropFirst())
        for (s, section) in rows.enumerated() where s >= path.section {
            for (i, row) in section.enumerated() where s > path.section || i > path.item {
                candidates += Self.fields(in: views[row])
            }
            if !candidates.isEmpty { break }
        }
        guard let next = candidates.first, let field = next.field ?? next.textArea else { return false }
        carryGroupedRow(containing: next)
        chooseFocus(next)
        return field.becomeFirstResponder()
    }

    /// Carry a field's row into a native cell before focus. Read native geometry
    /// because rows with no cell wait in a hidden authored section.
    func carryGroupedRow(containing node: NodeView) {
        guard let list = groupedLists?.scroller(for: node.id),
              node.window == nil || sequence(first: node as UIView, next: \.superview).contains(where: { $0.isHidden }),
              let frame = groupedLists?.projectedRect(for: node, in: list) else { return }
        let visible = list.bounds.inset(by: list.adjustedContentInset), insets = list.adjustedContentInset
        var y = list.contentOffset.y
        if frame.maxY > visible.maxY { y += frame.maxY - visible.maxY } else if frame.minY < visible.minY { y -= visible.minY - frame.minY }
        y = min(max(y, -insets.top), max(-insets.top, list.contentSize.height + insets.bottom - list.bounds.height))
        let offset = PixelGrid.offset(CGPoint(x: list.contentOffset.x, y: y), in: list)
        // Jump with the destination cells when the two ports do not overlap. UIKit lays out the
        // destination immediately, so animating the offset through the intervening space shows no cells.
        if ExactEnv.agentFreezes || abs(offset.y - list.contentOffset.y) >= visible.height {
            UIView.performWithoutAnimation {
                list.contentOffset = offset
                carryRows(laying: list)
            }
        } else {
            UIView.animate(withDuration: 0.25) { list.contentOffset = offset }
            carryRows(laying: list)
        }
    }

    /// The grouped list cell `node` is carried in: its collection view, the
    /// list's node and the row's place.
    private static func listCell(of node: NodeView) -> (UICollectionView, NodeView, IndexPath)? {
        var at: UIView? = node
        while let view = at, !(view is UICollectionViewCell && view.superview is GroupedScroller) { at = view.superview }
        guard let cell = at as? UICollectionViewCell, let list = cell.superview as? UICollectionView,
              let owner = list.superview as? NodeView, let path = list.indexPath(for: cell) else { return nil }
        return (list, owner, path)
    }

    /// The enabled text fields and areas in a row, in document order.
    private static func fields(in row: NodeView?) -> [NodeView] {
        guard let row else { return [] }
        var out: [NodeView] = []
        func walk(_ node: NodeView) {
            if (node.field != nil || node.textArea != nil), !node.disabled, node.props["inert"] != "true" { out.append(node) }
            for case let child as NodeView in node.container.subviews { walk(child) }
        }
        walk(row)
        return out
    }
}

extension Presenter {
    /// Sends HTML's `cancel` to the search field `id` as the person closes its search, and says whether its action
    /// called `preventDefault()`, which keeps the field's text (`HeaderSearch.cancelKeepsText`).
    package func searchCancelPreventsReset(_ id: UInt32) -> Bool {
        guard let session else { return false }
        let previous = defaultPrevented
        defaultPrevented = false
        defer { defaultPrevented = previous }
        session.applyInput(session.runtime.cancel(id, now: session.now()))
        return defaultPrevented
    }
}

extension Presenter {
    /// The editor the keyboard types into: the first responder, where it is one of the session's mounts, its native
    /// prompt or a route's bar search field.
    package var keyboardEditor: UIView? {
        guard let responder = FirstResponder.current as? UIView, responder is UIKeyInput,
              mounts(responder) || responder === keyboardPrompt
                || navigation.primaryRouteSurfaces.contains(where: { $0.headerSearchEditor === responder }) else { return nil }
        return responder
    }
    var hasKeyboardEditor: Bool { keyboardEditor != nil }

    package func ownsKeyboard(in container: UIView) -> Bool { edits(in: container) || editsInBar(of: container) }
    package func edits(in container: UIView) -> Bool { keyboardEditor?.isDescendant(of: container) == true }
    /// Whether this route owns the editing search field.
    package func editsInBar(of container: UIView) -> Bool {
        guard let editor = keyboardEditor else { return false }
        return (ViewPresentation.controller(for: container) as? any RouteSurface)?.headerSearchEditor === editor
    }
    #if !os(tvOS)
    func updateKeyboardEndFrame(from n: Notification) {
        if let screen = n.object as? UIScreen, let current = viewport.window?.screen, screen !== current { return }
        if n.name == UIResponder.keyboardWillChangeFrameNotification { owners.keyboardTransitioning = true }
        else if n.name == UIResponder.keyboardDidChangeFrameNotification { owners.keyboardTransitioning = false }
        guard let end = n.userInfo?[UIResponder.keyboardFrameEndUserInfoKey] as? CGRect else { return }
        let screenMaxY = (n.object as? UIScreen ?? viewport.window?.screen)?.bounds.maxY ?? .infinity
        keyboardEndFrame = (end.height > 0 && end.minY < screenMaxY) ? end : nil
    }

    @objc func keyboardHidden(_ n: Notification) {
        if let screen = n.object as? UIScreen, let current = viewport.window?.screen, screen !== current { return }
        owners.keyboardTransitioning = false
        keyboardEndFrame = nil
        refitKeyboard(duration: n.userInfo?[UIResponder.keyboardAnimationDurationUserInfoKey] as? Double ?? 0,
                      curve: n.userInfo?[UIResponder.keyboardAnimationCurveUserInfoKey] as? UInt ?? 7)
    }
    #endif

    /// The docked keyboard's occupied geometry in its owning container.
    package func keyboardGuideTop(in container: UIView) -> CGFloat? {
        #if os(tvOS)
        return nil
        #else
        guard let window = container.window, hasKeyboardEditor else { return nil }
        let guide: CGRect
        if let view = container as? ExactView {
            guard view.hasKeyboardGuide else { return nil }
            guide = view.keyboardGuideFrame
        } else {
            guide = container.keyboardLayoutGuide.layoutFrame
        }
        if guide.height > 0 { return guide.minY }
        guard let end = keyboardEndFrame else { return nil }
        let inWindow = window.convert(end, from: window.screen.coordinateSpace)
        if let sample = KeyboardSampleIOS.existing(in: window)?.sample, !sample.docked { return nil }
        guard inWindow.intersects(window.bounds), inWindow.width >= window.bounds.width - 1 else { return nil }
        let inContainer = container.convert(inWindow, from: window)
        return inContainer.height > 0 && inContainer.minY < container.bounds.maxY ? max(0, inContainer.minY) : nil
        #endif
    }
}
#endif
