// @ref LLP 1021 D2 — block-`anchor()` popover card lifecycle and source geometry on macOS.
#if os(macOS)
import AppKit

extension MenuHost {
    /// Whether `pop` opens as a painted block-`anchor()` card rather than
    /// `NSPopover`, `NSMenu`, or `NSAlert`.
    func isAnchorCard(_ pop: NodeView, contextMenu: Bool = false) -> Bool {
        !contextMenu && pop.usesAnchorCard && !isConfirmation(pop) && !isMenuShaped(pop)
    }

    /// Whether `source` (and optional inline `run`) is still live for an
    /// anchored card: live, attached to the page or a dialog, not on an
    /// inactive route or tab, and if a run, still present on its paragraph.
    /// Authored `inert`, `visibility: hidden`, and `display: none` keep it live.
    func anchorSourceLive(_ source: NodeView, run: UInt32?) -> Bool {
        guard let presenter, live(source), connected(source), !hidden(source, byRoute: true) else { return false }
        if let run {
            return presenter.textHost(run) === source && presenter.inlineText(run) != nil
        }
        return true
    }

    /// Whether an open `anchor()` card entry's source (if it named one) is still live.
    func anchorEntrySourceLive(_ entry: Entry) -> Bool {
        guard entry.sourced else { return true }
        guard let source = entry.source else { return false }
        return anchorSourceLive(source, run: entry.run)
    }

    /// CSS Anchor Positioning §3.3: an open popover cannot anchor to a source
    /// inside itself or inside a top-layer entry opened at or after `entry.order`.
    private func anchorSourceBlocked(_ source: NodeView, for entry: Entry) -> Bool {
        if contains(entry.popover, source) { return true }
        if entries.contains(where: { $0.order >= entry.order && contains($0.popover, source) }) { return true }
        if let presenter, presenter.dialogs.entries.contains(where: { $0.order >= entry.order && contains($0.dialog, source) }) {
            return true
        }
        return false
    }

    /// Source border-box rect in `entry.layer`'s coordinates, or `nil` when the
    /// card has no source, its source has no box (`display: none`), or its
    /// source lies in the same or a later top-layer entry.
    private func anchorSourceRect(for entry: Entry) -> CGRect? {
        guard let presenter, entry.sourced, let source = entry.source,
              !anchorSourceBlocked(source, for: entry) else { return nil }
        if entry.run == nil {
            if let bar = presenter.toolbar.anchor(of: source, in: entry.layer) { return bar }
            if let status = presenter.statusItems.anchor(of: source, in: entry.layer) { return status }
        }
        guard source.window != nil, presenter.hasAnchorBox(source) else { return nil }
        if entry.run == nil, let button = presenter.controls.controls[source.id] as? NativeButtonMac {
            if !source.drawnOffFrame { return button.convert(button.bounds, to: entry.layer) }
            return source.drawnRect(button.convert(button.bounds, to: source), in: entry.layer)
        }
        return presenter.anchorDrawnRect(source, run: entry.run, in: entry.layer)
    }

    /// Place an open painted `anchor()` card in `entry.layer` and return its frame.
    func layoutAnchorCard(_ entry: Entry) -> NSRect? {
        guard let presenter else { return nil }
        let source = anchorSourceRect(for: entry)
        return presenter.placeAnchorCard(entry.popover, source: source, in: entry.layer.bounds,
                                         flipped: &entry.anchorFlip, told: &entry.block)
    }
}
#endif
