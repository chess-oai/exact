// @ref LLP 1021 D2 — block-`anchor()` popover card lifecycle and source geometry on iOS and tvOS.
#if os(iOS) || os(tvOS)
import UIKit

extension MenuHost {
    /// Whether `pop` opens as a painted block-`anchor()` card rather than
    /// a native confirmation (`UIAlertController`) or pull-down (`UIMenu`).
    func isAnchorCard(_ pop: NodeView, context: Bool = false) -> Bool {
        !context && pop.usesAnchorCard && !isConfirmation(pop) && !pullsDown(pop)
    }

    /// Whether `source` is attached to the page or an open dialog (not
    /// detached from a missing `portal` destination).
    private func anchorConnected(_ source: NodeView) -> Bool {
        guard let presenter else { return false }
        if presenter.navigation.shownBarItem(source.id) != nil { return true }
        var at: UIView? = source
        while let view = at {
            if view === presenter.root || view === presenter.viewport { return true }
            if presenter.dialogs.presented.contains(where: { $0.view === view }) { return true }
            at = presenter.listenerParent(of: view) ?? view.superview
        }
        return false
    }

    /// Whether `source` (and optional inline `run`) is still live for an
    /// anchored card: live, attached, not on an inactive route or tab, and if
    /// a run, still present on its paragraph. Authored `inert`,
    /// `visibility: hidden`, and `display: none` keep it live.
    func anchorSourceLive(_ source: NodeView, run: UInt32?) -> Bool {
        guard let presenter, live(source), anchorConnected(source),
              !presenter.navigation.isInactiveRoute(containing: source) else { return false }
        if let run {
            return presenter.textHost(run) === source && presenter.inlineText(run) != nil
        }
        return true
    }

    /// Close any open `anchor()` card whose source left the tree, detached from
    /// a missing portal, moved to an inactive route or tab, or lost its run.
    func syncAnchorCards() {
        guard let presenter else { return }
        for (id, entry) in agentOpen where entry.anchorFlip != nil {
            guard let sourceID = entry.source else { continue }
            guard let source = presenter.views[sourceID],
                  source.incarnation == entry.sourceIncarnation,
                  anchorSourceLive(source, run: entry.run) else {
                drop(id)
                continue
            }
        }
    }

    /// CSS Anchor Positioning §3.3: an open popover cannot anchor to a source
    /// inside itself or inside a top-layer entry opened at or after `entry.order`.
    private func anchorSourceBlocked(_ source: NodeView, for entry: Lifted) -> Bool {
        if let pop = entry.popover, source.isDescendant(of: pop) { return true }
        return agentOpen.values.contains { other in
            other.order >= entry.order && other.popover.map { source.isDescendant(of: $0) } == true
        }
    }

    /// Source border-box rect in `entry.layer`'s coordinates, or `nil` when the
    /// card has no source, its source has no box (`display: none`), or its
    /// source lies in the same or a later top-layer entry.
    private func anchorSourceRect(for entry: Lifted) -> CGRect? {
        guard let presenter, let sourceID = entry.source,
              let source = presenter.views[sourceID],
              source.incarnation == entry.sourceIncarnation,
              !anchorSourceBlocked(source, for: entry) else { return nil }
        if entry.run == nil, let drawn = presenter.barAnchor(of: source, in: entry.layer) {
            return drawn
        }
        guard source.window != nil, presenter.hasAnchorBox(source) else { return nil }
        if entry.run == nil, source.isNativeButton, let control = presenter.controls.controls[source.id] {
            return source.drawnRect(control.convert(control.bounds, to: source), in: entry.layer)
        }
        return presenter.anchorDrawnRect(source, run: entry.run, in: entry.layer)
    }

    /// Place an open painted popover in `placement`, using the kernel's
    /// block-`anchor()` solver for `anchor()` cards and `PositionArea` otherwise.
    func placeLifted(_ entry: Lifted, _ pop: NodeView, in placement: CGRect) {
        guard let presenter else { return }
        if entry.anchorFlip != nil {
            let source = anchorSourceRect(for: entry)
            guard let rect = presenter.placeAnchorCard(pop, source: source, in: placement,
                                                       flipped: &entry.anchorFlip, told: &entry.block) else { return }
            let center = CGPoint(x: rect.minX + rect.width / 2, y: rect.minY + rect.height / 2)
            if pop.bounds.size != rect.size { pop.bounds.size = rect.size }
            if pop.center != center { pop.center = center }
            return
        }
        let opener = entry.source.flatMap { presenter.views[$0] }
        // An opener out of the window for now (its sheet leaving) keeps the place it gave while the card fits the
        // region; one that no longer fits it (the keys back) is measured again from that place
        let keeps = opener?.window == nil && entry.anchor != nil && placement.insetBy(dx: -0.5, dy: -0.5).contains(pop.frame)
        guard let source = opener, source.window != nil || entry.anchor != nil, !keeps else {
            // An opener gone recentres it, or one placed by its insets goes there.
            if opener == nil || entry.anchor == nil {
                if let at = presenter.placeAtInset(pop, laid: pop.bounds.size, told: &entry.block, in: entry.layer, bounds: placement) {
                    pop.center = CGPoint(x: at.origin.x + at.size.width / 2, y: at.origin.y + at.size.height / 2)
                } else { pop.center = CGPoint(x: placement.midX, y: placement.midY) }
            }
            return
        }
        var (anchor, scroll) = entry.anchor ?? (.zero, .zero)
        if source.window != nil {
            if let run = entry.run, let drawn = presenter.anchorDrawnRect(source, run: run, in: entry.layer) {
                (anchor, scroll) = (drawn, presenter.anchorScroll(source, outside: entry.layer))
            } else {
                let anchorView: UIView = source.isNativeButton ? presenter.controls.controls[source.id] ?? source : source
                (anchor, scroll) = (anchorView.convert(anchorView.bounds, to: entry.layer), presenter.anchorScroll(anchorView, outside: entry.layer))
                // A popover opens from what the bar draws for its source (`barAnchor`), not the hidden node (`agentOpen(barItem:)`).
                if let drawn = presenter.barAnchor(of: source, in: entry.layer) { (anchor, scroll) = (drawn, .zero) }
            }
            entry.anchor = (anchor, scroll)
        }
        // Sized in its option's region, as the web's (PopoverRegion.swift). The overflow's page: the
        // document less the bands past its area (status bar, home indicator).
        let at = presenter.placePainted(pop, laid: pop.bounds.size, anchor: anchor, scroll: scroll, pageScroll: presenter.viewport.contentOffset, overflow: PositionArea.overflow(of: pop, page: presenter.viewport.convert(CGRect(origin: .zero, size: presenter.viewport.contentSize).inset(by: presenter.pageMargins), to: entry.layer)),
                                        history: &entry.placement, told: &entry.block, in: entry.layer, bounds: placement)
        let center = CGPoint(x: at.origin.x + at.size.width / 2, y: at.origin.y + at.size.height / 2)
        // The size it was placed at, now: the region's frame comes with the layout its tell starts.
        if pop.bounds.size != at.size { pop.bounds.size = at.size }
        if pop.center != center { pop.center = center }
    }
}
#endif
