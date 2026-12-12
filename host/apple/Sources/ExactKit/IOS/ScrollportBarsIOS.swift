// LLP 1123 D12: a scroller's own bars lie on its scrollport and do not scroll. The host mounts
// them in a holder over the scroller's scroll view or collection, at the scroller's laid-out box
// and clipped to it, so its content scrolls under them while they keep their place. A touch on a
// bar goes to the bar and any other to the scroll view; the holder is no accessibility element,
// so each bar's controls are accessibility elements once, where they are drawn.
#if os(iOS) || os(tvOS)
import UIKit

/// The view that holds a scroller's bars over its scroll view, at its padding box and clipped to it.
package final class ScrollportHolder: UIView {
    /// A bar it holds, held weakly: a bar's view the pool parks or an exit ends lets it go.
    final class Bar {
        weak var view: NodeView?
        init(_ view: NodeView) { self.view = view }
    }
    /// The bars it holds, in order.
    var bars: [Bar] = []
    /// The scroller it holds them for.
    weak var owner: NodeView?

    package override init(frame: CGRect) {
        super.init(frame: frame)
        clipsToBounds = true
    }

    @available(*, unavailable)
    package required init?(coder: NSCoder) { fatalError("init(coder:) is not used") }

    #if os(tvOS)
    @available(tvOS 18.0, *)
    package override var isTransparentFocusItem: Bool { true }
    #endif

    // Send touches to bars in paint order, then to the scroll view beneath
    // Allow D12 `region` bars outside the scrollport bounds to hit-test in the owner's bar region
    package override func hitTest(_ point: CGPoint, with event: UIEvent?) -> UIView? {
        guard !isHidden, isUserInteractionEnabled else { return nil }
        if self.point(inside: point, with: event) {
            return NodeView.hitChildren(in: self, at: point, with: event)
        }
        guard NodeView.regionBars > 0 else { return nil }
        for entry in bars.reversed() {
            guard let bar = entry.view, bar.isRegionBar else { continue }
            if let hit = bar.hitTest(convert(point, to: bar), with: event) { return hit }
        }
        return nil
    }
}

package enum ScrollportBars {
    /// Replaces which bars lie on their parents' scrollports, by id, and mounts the children of
    /// each parent that changes again, as the kernel's `scrollportBars` op gives them
    /// (`NodeArena::on_scrollport`).
    package static func set(_ bars: Set<UInt32>, in presenter: Presenter) {
        guard let viewport = presenter.viewport as? Viewport, viewport.scrollportBars != bars else { return }
        let changed = viewport.scrollportBars.symmetricDifference(bars)
        viewport.scrollportBars = bars
        for (id, children) in viewport.childLists where !changed.isDisjoint(with: children) {
            if let parent = presenter.views[id] { presenter.placeChildren(parent, children) }
        }
    }

    /// `parent`'s children as its children op lists them less its bars on its scrollport, which
    /// this mounts in its holder in their order; the rest are the caller's to place in its
    /// container. A scroller's or row container's list is kept: `set` mounts it again when its bars
    /// change, and `authoredChildIDs` reads its order while `FixedOverlay` lifts a child out.
    static func place(_ parent: NodeView, _ ids: [UInt32], in presenter: Presenter) -> [UInt32] {
        guard let viewport = presenter.viewport as? Viewport else { return ids }
        if parent.scrollView != nil || parent.holdsRows || viewport.childLists[parent.id] != nil { viewport.childLists[parent.id] = ids.isEmpty ? nil : ids }
        let on = viewport.scrollportBars
        let bars = on.isEmpty ? [] : ids.filter(on.contains)
        guard !bars.isEmpty || parent.scrollportHolder != nil else { return ids }
        for id in bars where presenter.flats.isFlat(id) { presenter.flats.promote(id) }
        mount(bars.compactMap { presenter.views[$0] }, keeping: Set(ids), in: parent, presenter)
        return bars.isEmpty ? ids : ids.filter { !on.contains($0) }
    }

    /// Keeps `parent`'s holder at its padding box, the bars' coordinates its border box's, and over its
    /// scroll view or collection, which a backend may just have mounted or a restyle moved.
    package static func raise(in parent: NodeView) {
        guard let holder = parent.scrollportHolder else { return }
        let border = parent.scrollBorderWidths
        let frame = parent.laidOutBox.inset(by: border)
        let borderOrigin = CGPoint(x: border.left, y: border.top)
        if holder.frame != frame { holder.frame = frame }
        if holder.bounds.origin != borderOrigin { holder.bounds.origin = borderOrigin }
        parent.bringSubviewToFront(holder)
    }

    /// `holder`'s last view, a bar that left with an exit, is gone: the holder goes too, its scroller with none.
    static func emptied(_ holder: ScrollportHolder) {
        guard holder.subviews.isEmpty, !holder.bars.contains(where: { $0.view?.superview === holder }), let parent = holder.owner,
              parent.scrollportHolder === holder else { return }
        holder.removeFromSuperview()
        parent.scrollportHolder = nil
        parent.scrollPortChanged()
    }

    private static func mount(_ bars: [NodeView], keeping ids: Set<UInt32>, in parent: NodeView, _ presenter: Presenter) {
        let holder = parent.scrollportHolder ?? {
            let made = ScrollportHolder(frame: parent.laidOutBox)
            made.owner = parent
            parent.addSubview(made)
            parent.scrollportHolder = made
            return made
        }()
        // A move between the holder and the container stays under the bars' authored parent: a press
        // held in a bar goes on (`NodeView.containerMoves`)
        GlassGroups.moving(in: parent) {
            // One no longer a bar but still a child moves into the container, where the caller places
            // it; one no longer a child goes, as the container's children do, unless it leaves with
            // its exit, is parked or is retained, which the holder keeps until it goes
            for old in holder.bars.compactMap(\.view) where !bars.contains(old) && old.superview === holder {
                if ids.contains(old.id) {
                    parent.container.addSubview(old)
                } else if !presenter.pool.isParked(old), !presenter.isLeaving(old), !presenter.modals.retainsRemovedView(old) {
                    old.removeFromSuperview()
                }
            }
            for (i, bar) in bars.enumerated() where bar.superview !== holder || holder.bars.firstIndex(where: { $0.view === bar }) != i {
                holder.insertSubview(bar, at: min(i, holder.subviews.count))
            }
        }
        holder.bars = bars.map(ScrollportHolder.Bar.init)
        holder.clipsToBounds = !bars.contains(where: \.isRegionBar)
        if bars.isEmpty, holder.subviews.isEmpty {
            holder.removeFromSuperview()
            parent.scrollportHolder = nil
        } else {
            raise(in: parent)
        }
        // A scroller with bars keeps its scroll view at the border box (`NodeView.paddingBoxInset`)
        parent.scrollPortChanged()
    }
}

extension NodeView {
    /// Live `NodeView`s whose `safe_area_bar` style includes `region`.
    /// Owned by the main thread; off-main `deinit` dispatches its decrement there.
    package internal(set) static var regionBars = 0
    #if DEBUG
    static var regionBarHitWalksForTests = 0
    #endif

    private static func styleIsRegionBar(_ value: BatchValue?) -> Bool {
        guard let raw = value?.string else { return false }
        return raw == "region" || raw.split(separator: " ").contains("region")
    }

    private static func decrementRegionBars() {
        assert(regionBars > 0)
        if regionBars > 0 { regionBars -= 1 }
    }

    func syncRegionBar() {
        assert(Thread.isMainThread)
        let next = Self.styleIsRegionBar(style["safe_area_bar"])
        guard next != isRegionBar else { return }
        isRegionBar = next
        if next {
            Self.regionBars += 1
        } else {
            Self.decrementRegionBars()
        }
        if let holder = superview as? ScrollportHolder {
            holder.clipsToBounds = !holder.bars.contains { $0.view?.isRegionBar == true }
        }
    }

    nonisolated static func releaseRegionBar() {
        if Thread.isMainThread {
            MainActor.assumeIsolated { decrementRegionBars() }
        } else {
            DispatchQueue.main.async { MainActor.assumeIsolated { decrementRegionBars() } }
        }
    }

    /// Hit-tests direct D12 `region` bar children when a touch falls outside this box's border box.
    package func hitRegionBars(at point: CGPoint, with event: UIEvent?) -> UIView? {
        guard Self.regionBars > 0 else { return nil }
        #if DEBUG
        Self.regionBarHitWalksForTests += 1
        #endif
        if let holder = scrollportHolder, !holder.isHidden, holder.isUserInteractionEnabled {
            let p = convert(point, to: holder)
            for entry in holder.bars.reversed() {
                guard let bar = entry.view, bar.isRegionBar else { continue }
                if let hit = bar.hitTest(holder.convert(p, to: bar), with: event) { return hit }
            }
        }
        for bar in childNodes.reversed() where bar.isRegionBar && bar.superview === container {
            if let hit = bar.hitTest(convert(point, to: bar), with: event) { return hit }
        }
        return nil
    }
}
#endif
