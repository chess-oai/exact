// @ref LLP 1021 D2 — block-`anchor()` popover card placement shared by macOS, iOS and tvOS.
import CoreGraphics
import Foundation
#if os(macOS)
import AppKit
#else
import UIKit
#endif

extension NodeView {
    /// Whether this popover is a literal block-`anchor()` card
    /// (`exact_kernel::position_try::anchor::card_form`): `anchor_top` or
    /// `anchor_bottom` set with `position_area` unset (`none`) and not sticky.
    var usesAnchorCard: Bool {
        let area = style["position_area"]?.string ?? "none"
        guard area == "none", layoutPosition != "sticky" else { return false }
        return style["anchor_top"]?.string != nil || style["anchor_bottom"]?.string != nil
    }
}

extension Presenter {
    /// Whether `source` currently generates a layout box in the rendered tree:
    /// neither it nor any node ancestor has `display: none` or sits inside a
    /// closed popover or dialog (`visibility: hidden`, `clip-path`, and
    /// `backface-visibility: hidden` keep their boxes).
    func hasAnchorBox(_ source: NodeView) -> Bool {
        var at: NodeView? = source
        while let node = at {
            if node.style["display"]?.string == "none" { return false }
            if node.props["popover"] != nil, !menus.isOpen(node), !dialogs.owns(node) { return false }
            if node.props["semanticTag"] == "dialog", node.props["popover"] == nil, !dialogs.owns(node) { return false }
            at = node.nodeSuperview
        }
        return true
    }

    /// Drawn bounds of `source` (or its inline `run`) in `layer`'s coordinates,
    /// including 2D/3D transforms, scrolled ancestors and multi-column fragments.
    func anchorDrawnRect(_ source: NodeView, run: UInt32?, in layer: SpaceView) -> CGRect? {
        let local: CGRect
        if let run {
            guard textHost(run) === source, let text = inlineText(run), let bounds = source.inlineBounds(text) else { return nil }
            local = bounds
        } else {
            local = source.laidOutBox
        }
        let rect = source.drawnRect(local, in: layer)
        guard rect.origin.x.isFinite, rect.origin.y.isFinite, rect.size.width.isFinite, rect.size.height.isFinite,
              rect.size.width >= 0, rect.size.height >= 0 else { return nil }
        return rect
    }

    /// Place a block-`anchor()` popover via the kernel solver (`anchor::place` +
    /// `viewport_origin_measured`) and queue its chosen `HostBlock` (`tellRegion`).
    func placeAnchorCard(_ pop: NodeView, source: CGRect?, in bounds: CGRect,
                         flipped: inout Bool?, told: inout HostBlock?) -> CGRect? {
        guard let session else { return nil }
        let shifted = source.map { $0.offsetBy(dx: -bounds.minX, dy: -bounds.minY) }
        guard let placed = session.runtime.placeAnchorPopover(pop.id, source: shifted, viewport: bounds.size, flipped: flipped ?? false) else {
            return nil
        }
        flipped = placed.flipped
        tellRegion(pop.id, placed.block, told: &told)
        return CGRect(origin: CGPoint(x: bounds.minX + placed.origin.x, y: bounds.minY + placed.origin.y), size: placed.size)
    }
}
