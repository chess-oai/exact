// CSS scroll snap on UIKit (LLP 1008 §9, "Scroll snap"): UIKit projects
// where a drag comes to rest and owns the deceleration there; the snap
// position the rule picks (`ScrollSnap.swift`) replaces the projection.
#if os(iOS) || os(tvOS)
import UIKit

extension NodeView {
    /// Its scroll view's snapping: the node's own scroller's, or that of a
    /// platform scroll view it scrolls in.
    var scrollSnap: ScrollSnap.State? {
        extras?.nativeScrollView == nil ? scroll?.snap : extras?.nativeScrollSnap
    }

    /// The scroll view leaves the node: its snapping is not the next node's.
    func resetScrollSnap() {
        scroll?.snap = ScrollSnap.State()
        if extras?.nativeScrollSnap != nil { extras?.nativeScrollSnap = ScrollSnap.State() }
    }

    package func scrollViewWillEndDragging(_ scrollView: UIScrollView, withVelocity velocity: CGPoint, targetContentOffset: UnsafeMutablePointer<CGPoint>) {
        guard scrollView === self.scrollView else { return }
        var listVelocity = velocity
        let proposed = targetContentOffset.pointee
        // `scrolldragend` (Charlie, 2026-11-10): UIKit's velocity, points per
        // millisecond and positive as the offset grows, as the web's
        // scrollLeft/scrollTop, and the rest decided below, in those coordinates.
        // Where a rule here decides the rest (a snap, a sheet's list, a pinch, a
        // swipe row), UIKit takes it, with an axis the style hides where it is.
        // Else UIKit's own rest stands: a changed one makes UIKit decelerate to
        // it exactly, with no bounce at an edge.
        defer {
            var rest = targetContentOffset.pointee
            if let sv = scrollView as? ScrollView {
                (rest, listVelocity) = sv.reportedDragEnd(rest, velocity: listVelocity)
                if targetContentOffset.pointee != proposed { targetContentOffset.pointee = rest }
            }
            if handlers.contains("scrolldragend"), listVelocity.x.isFinite, listVelocity.y.isFinite {
                presenter?.scrollDrag(id, (listVelocity, CGPoint(x: rest.x + scrollLeftInset(scrollView), y: rest.y + scrollTopInset(scrollView))))
            }
        }
        var start = dragStart(scrollView)
        #if os(iOS)
        if PinchLift.consume(for: scrollView) {
            targetContentOffset.pointee = scrollView.contentOffset
            listVelocity = .zero
            return
        }
        if let list = (heightRecognizer as? SheetScrollGesture)?.listDrag(in: scrollView) {
            start.y = list.start
            if list.atStart {
                targetContentOffset.pointee.y = -scrollView.adjustedContentInset.top
                listVelocity.y = 0
            }
        }
        // A painted swipe row's full swipe decides where it rests (PaintedSwipesIOS.swift).
        defer { if swipeOwner { presenter?.swipeActions.paintedWillEnd(self, scrollView, target: targetContentOffset) } }
        #endif
        targetContentOffset.pointee = snappedOffset(targetContentOffset.pointee, in: scrollView, release: scrollView.contentOffset,
                                                    drag: (start, listVelocity))
    }

    /// Where the drag that is ending began: its pan's translation, which
    /// moved the offset the other way, from where the offset is.
    private func dragStart(_ scrollView: UIScrollView) -> CGPoint {
        let moved = scrollView.panGestureRecognizer.translation(in: scrollView)
        return CGPoint(x: scrollView.contentOffset.x + moved.x, y: scrollView.contentOffset.y + moved.y)
    }

    /// UIKit's paging (`isPagingEnabled`, SwiftUI's `.paging`) for a scroller
    /// whose snap it is (LLP 1008 §9, as amended for #219): one mandatory
    /// axis, a snapport that is the whole scroll view along it (no inset,
    /// border or `scroll-padding`), no inset above or below it whichever its
    /// axis, every snap position (alignment and `scroll-margin` applied) at a
    /// multiple of the snapport, every area `scroll-snap-stop: always`, and a position at every multiple UIKit
    /// pages to, from the start to the content's end: UIKit rests only at
    /// those, so a missing page would be a rest with no area (a virtualized
    /// list's unmounted pages are missing, and it snaps by the rule). UIKit
    /// then moves one page a flick and settles as its pagers do. Set as a
    /// drag begins.
    func pagesByViewport(_ scrollView: UIScrollView) -> Bool {
        let inset = scrollView.adjustedContentInset
        guard let kind = ScrollSnap.Kind(style["scroll_snap_type"]?.string), kind.mandatory, kind.x != kind.y,
              kind.y ? scrollView.allowsVerticalScroll : scrollView.allowsHorizontalScroll,
              inset.top == 0, inset.bottom == 0, kind.y || inset.left == 0 && inset.right == 0 else { return false }
        let vertical = kind.y, port = vertical ? scrollView.bounds.height : scrollView.bounds.width
        let sides = vertical ? ["top", "bottom"] : ["left", "right"]
        guard port > 0, sides.allSatisfy({ number("border_width_\($0)", number("border_width")) == 0 && (style["scroll_padding_\($0)"]?.length(basis: port) ?? 0) == 0 }) else { return false }
        let content = vertical ? scrollView.contentSize.height : scrollView.contentSize.width
        let count = Int((content / port).rounded())
        guard count > 0, abs(content - CGFloat(count) * port) < 0.5 else { return false }
        var pageAt = Set<Int>()
        for area in snapAreas(vertical, in: scrollView, port: port, range: 0...CGFloat(count - 1) * port).areas {
            let page = (area.from / port).rounded()
            guard area.stop, area.to - area.from < 0.5, abs(area.from - page * port) < 0.5 else { return false }
            pageAt.insert(Int(page))
        }
        return pageAt == Set(0..<count)
    }

    /// As a drag begins: UIKit's paging on while `pagesByViewport` holds,
    /// and off once it no longer does where it was on. A scroller with no
    /// snap is left as a hatch may have set it.
    func pageIfPager(_ scrollView: UIScrollView) {
        #if !os(tvOS) // tvOS's scroll views have no paging: focus moves them
        guard let sv = scrollView as? ScrollView, sv === self.scrollView else { return }
        let pages = pagesByViewport(sv)
        if pages || sv.snapPages { sv.isPagingEnabled = pages; sv.snapPages = pages }
        #endif
    }

    /// A paging drag ended: UIKit sends no `scrollViewWillEndDragging` then,
    /// so its `scrolldragend` is sent here, with the page the rule picks.
    func pagedDragEnded(_ scrollView: UIScrollView) {
        #if os(tvOS)
        return
        #else
        guard scrollView === self.scrollView, scrollView.isPagingEnabled else { return }
        let suppressed = PinchLift.consume(for: scrollView)
        if suppressed { scrollView.setContentOffset(scrollView.contentOffset, animated: false) }
        let pan = suppressed ? .zero : scrollView.panGestureRecognizer.velocity(in: scrollView)
        var velocity = CGPoint(x: -pan.x / 1000, y: -pan.y / 1000)
        let reach = 0.99 / (1 - 0.99), at = scrollView.contentOffset
        var rest = suppressed ? at : snappedOffset(CGPoint(x: at.x + velocity.x * reach, y: at.y + velocity.y * reach), in: scrollView, release: at,
                                  drag: (dragStart(scrollView), velocity))
        if let sv = scrollView as? ScrollView { (rest, velocity) = sv.reportedDragEnd(rest, velocity: velocity) }
        // The rule's rest is recorded either way, for a re-snap after layout (`resnap`).
        guard handlers.contains("scrolldragend") else { return }
        presenter?.scrollDrag(id, (velocity, CGPoint(x: rest.x + scrollLeftInset(scrollView), y: rest.y + scrollTopInset(scrollView))))
        #endif
    }

    /// UIKit's deceleration for a scroller: its fast rate where a snap is
    /// mandatory, as a paging scroller's, else its normal one.
    var snapDeceleration: UIScrollView.DecelerationRate {
        ScrollSnap.Kind(style["scroll_snap_type"]?.string)?.mandatory == true ? .fast : .normal
    }

    /// Where a scroll projected to rest at `proposed` rests, on each axis
    /// `scroll-snap-type` names: optionally only at the snap areas holding a
    /// target the agent reveals, and, released at `release`, not past an
    /// `always` area's position; a `drag` that began at `start` and lifted
    /// at `velocity` (points per millisecond) flicks on past where it began
    /// (`ScrollSnap.rest`).
    func snappedOffset(_ proposed: CGPoint, in scrollView: UIScrollView, revealing target: UIView? = nil, release: CGPoint? = nil,
                       drag: (start: CGPoint, velocity: CGPoint)? = nil) -> CGPoint {
        snapTarget(proposed, in: scrollView, revealing: target, release: release, drag: drag) ?? proposed
    }

    /// `snappedOffset`'s, or `nil` when no axis snaps: no snap type, no snap
    /// area, or a `proximity` snap too far from every area.
    func snapTarget(_ proposed: CGPoint, in scrollView: UIScrollView, revealing target: UIView? = nil, release: CGPoint? = nil,
                    drag: (start: CGPoint, velocity: CGPoint)? = nil, keeping: Bool = false) -> CGPoint? {
        guard let kind = ScrollSnap.Kind(style["scroll_snap_type"]?.string) else { return nil }
        var result = proposed, snapped = false
        let x = drag.map { ($0.start.x, ScrollSnap.way($0.velocity.x)) }, y = drag.map { ($0.start.y, ScrollSnap.way($0.velocity.y)) }
        if kind.x, keeping || scrollView.allowsHorizontalScroll,
           let r = rest(false, kind, proposed.x, in: scrollView, revealing: target, release: release?.x ?? proposed.x, flick: x, keeping: keeping) {
            result.x = r; snapped = true
        }
        if kind.y, keeping || scrollView.allowsVerticalScroll,
           let r = rest(true, kind, proposed.y, in: scrollView, revealing: target, release: release?.y ?? proposed.y, flick: y, keeping: keeping) {
            result.y = r; snapped = true
        }
        return snapped ? result : nil
    }

    /// CSS Scroll Snap 1 §4.1.3: after a batch whose `layout` may have moved
    /// the areas, a mandatory scroller at rest on one follows it, and when it
    /// went, rests on the position nearest (`ScrollSnap.resnap`). §4.1.2: one
    /// whose type a commit turned mandatory is re-snapped, from the area it
    /// rested on or to the position nearest, once no scroll holds it and it
    /// has a layout box (`ScrollSnap.State.typeChangeOwed`).
    func resnap(layout: Bool = true) {
        guard let sv = scrollView, let state = scrollSnap else { return }
        let owed = state.typeChangeOwed
        // The owed re-snap is the outermost batch's to judge, or a scroll's end (`Presenter.settleOwedSnaps`).
        guard owed != layout else { return }
        guard ScrollSnap.Kind(style["scroll_snap_type"]?.string)?.mandatory == true else { return state.finishTypeChange() }
        // Skip snapping while a finger, UIKit scroll/zoom, or the app's own motion holds the scroll view
        guard !scrollUnderWay(sv), !authorOwnsScroll(sv), !followingEndAnimated, toTopBegan == nil,
              scrollEnd?.live != true else { return }
        if owed {
            guard hasLayoutBox, hiddenScroll == nil, pendingScrollTop == nil, pendingScrollLeft == nil, !sv.bounds.isEmpty else { return }
        } else {
            guard sv is ScrollView else { return }
        }
        let at = sv.contentOffset, target = snapTarget(at, in: sv, keeping: true)
        if owed { state.finishTypeChange() }
        guard let target else { return }
        var to = PixelGrid.offset(target, in: sv)
        if owed {
            // An axis that does not snap is not moved to the pixel grid.
            if target.x == at.x { to.x = at.x }
            if target.y == at.y { to.y = at.y }
        }
        guard abs(to.x - at.x) > 0.5 || abs(to.y - at.y) > 0.5, !PixelGrid.same(to, at, in: sv) else { return }
        ScrollView.writingOffset { sv.contentOffset = to }
    }

    /// CSS Scroll Snap 1 §4.1.2: snap an authored programmatic scroll destination (`scrollLeft` / `scrollTop`)
    /// along the axes `scroll-snap-type` names (with `release: to` so explicit jumps ignore `scroll-snap-stop: always`).
    /// An offset Exact carries (`authored == false`) keeps where the reader was without snapping.
    func snapAuthoredScroll(in sv: UIScrollView, left: Double?, top: Double?, authored: Bool) -> (left: Double?, top: Double?) {
        let to = scrollTarget(in: sv, left: left, top: top)
        guard authored else { return (left, top) }
        if let snapped = snapTarget(to, in: sv, release: to) {
            return (snapped.x != to.x ? Double(snapped.x + scrollLeftInset(sv)) : left,
                    snapped.y != to.y ? Double(snapped.y + scrollTopInset(sv)) : top)
        }
        if abs(to.x - sv.contentOffset.x) > 0.5 { scrollSnap?.rested[0] = .init() }
        if abs(to.y - sv.contentOffset.y) > 0.5 { scrollSnap?.rested[1] = .init() }
        return (left, top)
    }

    /// A scroll ended, outside a batch: the re-snap it held, if one is owed.
    package func finishPendingSnap() {
        guard scrollSnap?.typeChangeOwed == true, let presenter, !presenter.applying, !presenter.resetting, presenter.views[id] === self else { return }
        resnap(layout: false)
    }

    private func rest(_ vertical: Bool, _ kind: ScrollSnap.Kind, _ proposed: CGFloat, in scrollView: UIScrollView, revealing target: UIView?, release: CGFloat,
                      flick: (start: CGFloat, way: CGFloat)?, keeping: Bool) -> CGFloat? {
        // The snapport is the padding box less UIKit's insets and
        // `scroll-padding` (§4.1); positions are where its start is in the
        // content, which starts at the border box: an offset plus `shift`.
        let size = vertical ? scrollView.bounds.height : scrollView.bounds.width
        let inset = scrollView.adjustedContentInset
        let (before, after) = snapportInsets(size, vertical: vertical)
        let lead = (vertical ? inset.top : inset.left), trail = (vertical ? inset.bottom : inset.right)
        let shift = lead + before
        let port = size - lead - trail - before - after
        guard port > 0 else { return nil }
        let content = vertical ? scrollView.contentSize.height : scrollView.contentSize.width
        let range = (-lead + shift)...max(-lead, content + trail - size) + shift
        let found = snapAreas(vertical, in: scrollView, port: port, range: range, holding: target), held = found.held
        var areas = found.areas
        let wanted = proposed + shift
        // A virtualized list's rows past its mounted ones (LLP 1008 §9, as amended for #219).
        let distance = areas.map { abs(min($0.to, max($0.from, wanted)) - wanted) }.min() ?? .infinity
        if distance > 0, held.isEmpty, let snapshot = presenter?.collections.snapshot(id), snapshot.horizontal != vertical,
           let position = presenter?.session?.runtime.collectionSnap(id, proposed: Double(wanted), port: Double(port),
                minimum: Double(range.lowerBound), maximum: Double(range.upperBound), distance: Double(distance)) {
            areas.append(ScrollSnap.Area(from: CGFloat(position), to: CGFloat(position), stop: false))
        }
        let axis = vertical ? 1 : 0, state = scrollSnap
        func pick() -> CGFloat? {
            keeping
                ? ScrollSnap.resnap(areas, rested: state?.rested[axis] ?? .init(), current: wanted, mandatory: kind.mandatory, port: port,
                                    typeChanged: state?.typeChangeOwed == true)
                : ScrollSnap.rest(held.isEmpty ? areas : held, projected: wanted, release: release + shift, start: flick.map { $0.start + shift },
                                  way: flick?.way ?? 0, mandatory: kind.mandatory || !held.isEmpty, port: port)
        }
        guard var rest = pick() else {
            // A proximity release the rule leaves where it is rests on no area.
            if !keeping, !kind.mandatory { state?.rested[axis] = .init() }
            return nil
        }
        // An unmounted `always` row between the release and the rest holds it too.
        if held.isEmpty, !keeping, abs(rest - release - shift) > 0.5, presenter?.collections.snapshot(id)?.horizontal == !vertical,
           let stop = presenter?.session?.runtime.collectionSnapStop(id, release: Double(release + shift), rest: Double(rest), port: Double(port),
                                                                     minimum: Double(range.lowerBound), maximum: Double(range.upperBound)) {
            areas.append(ScrollSnap.Area(from: CGFloat(stop), to: CGFloat(stop), stop: true))
            rest = pick() ?? rest
        }
        if let state { state.rested[axis] = ScrollSnap.Rested(rest, in: areas, kept: keeping ? state.rested[axis].id : 0) }
        return rest - shift
    }

    /// The snap areas along one axis in `scrollView`'s content, their
    /// positions where the snapport's start rests, and those of them holding
    /// `target`.
    private func snapAreas(_ vertical: Bool, in scrollView: UIScrollView, port: CGFloat, range: ClosedRange<CGFloat>,
                           holding target: UIView? = nil) -> (areas: [ScrollSnap.Area], held: [ScrollSnap.Area]) {
        var areas: [ScrollSnap.Area] = [], held: [ScrollSnap.Area] = []
        /// `id`'s area when it has an alignment on this axis: its border box
        /// (`box`, in `scrollView`) grown by `scroll-margin` (§4.3).
        func area(_ id: UInt32, _ style: NodeStyle, _ box: @autoclosure () -> CGRect) -> ScrollSnap.Area? {
            guard let align = ScrollSnap.align(style["scroll_snap_align"]?.string, vertical: vertical) else { return nil }
            let rect = IntoView.area(box(), style: style)
            let area = ScrollSnap.area(lo: vertical ? rect.minY : rect.minX, hi: vertical ? rect.maxY : rect.maxX, align: align,
                                       stop: style["scroll_snap_stop"]?.string == "always", port: port, range: range, id: id)
            areas.append(area)
            return area
        }
        func visit(_ view: UIView) {
            for case let node as NodeView in view.subviews where !node.isHidden {
                if let found = area(node.id, node.style, node.convert(node.bounds, to: scrollView)),
                   let target, target === node || target.isDescendant(of: node) { held.append(found) }
                // A nested scroll container captures its own snap areas, `hidden`
                // included without a UIScrollView; `clip` does not (CSS Overflow 3 §3.1).
                if node.scrollView == nil && !ScrollSnap.ownsAreas(node.style["overflow_x"]?.string, node.style["overflow_y"]?.string) {
                    visit(node.container)
                    visitFlat(node.id, in: node)
                }
            }
        }
        /// The flat leaves under `parent`, drawn in `host`'s container
        /// (`FlatLeavesIOS.swift`): a marker that paints nothing is a layer,
        /// not a view, and its area is read from its frame. None holds a view
        /// an agent reveals, and none clips, so none owns the areas under it.
        func visitFlat(_ parent: UInt32, in host: NodeView) {
            guard let flats = presenter?.flats, let ids = flats.children(of: parent) else { return }
            for id in ids {
                guard let leaf = flats.leaves[id], !leaf.layer.isHidden else { continue }
                _ = area(id, leaf.style, host.container.convert(flats.frameInHost(id) ?? leaf.frame, to: scrollView))
                visitFlat(id, in: host)
            }
        }
        // A node scroller holds its children in its content view (`ScrollContent`)
        visit((scrollView as? ScrollView)?.content ?? scrollView)
        return (areas, held)
    }
}
#endif
