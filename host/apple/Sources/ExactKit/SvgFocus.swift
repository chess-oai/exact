// Shared registry and focus-ring coordination for focusable SVG child elements
// on macOS, iOS, and tvOS (LLP 1055.000 D17).
#if os(macOS) || os(iOS) || os(tvOS)
#if os(macOS)
import AppKit
#else
import UIKit
#endif
import CoreGraphics

/// Tracks rendered, non-shadow interactive SVG elements across every live `svg`
/// view in a `Presenter` so `FocusEvents`, `focus(id)`, `blur(id)`, Tab order,
/// and per-shape accessibility resolve them in O(1) without walking the view tree.
final class SvgFocusRegistry {
    private var itemsByOwner: [UInt32: [SvgInteractiveItem]] = [:]
    private var entryByNode: [UInt32: (owner: UInt32, item: SvgInteractiveItem)] = [:]

    var isEmpty: Bool { entryByNode.isEmpty }
    var ownerIds: Dictionary<UInt32, [SvgInteractiveItem]>.Keys { itemsByOwner.keys }

    func sync(owner: UInt32, items: [SvgInteractiveItem]) {
        if let previous = itemsByOwner[owner] {
            for old in previous where entryByNode[old.node]?.owner == owner {
                entryByNode.removeValue(forKey: old.node)
            }
        }
        if items.isEmpty {
            itemsByOwner.removeValue(forKey: owner)
            return
        }
        itemsByOwner[owner] = items
        for item in items {
            entryByNode[item.node] = (owner, item)
        }
    }

    func forget(owner: UInt32) {
        guard let previous = itemsByOwner.removeValue(forKey: owner) else { return }
        for old in previous where entryByNode[old.node]?.owner == owner {
            entryByNode.removeValue(forKey: old.node)
        }
    }

    func reset() {
        itemsByOwner.removeAll()
        entryByNode.removeAll()
    }

    func items(in owner: UInt32) -> [SvgInteractiveItem] {
        itemsByOwner[owner] ?? []
    }

    func entry(for nodeId: UInt32) -> (owner: UInt32, item: SvgInteractiveItem)? {
        entryByNode[nodeId]
    }

    /// First live interactive SVG element matching authored `id`, ordered by
    /// logical view id (matching `Presenter.focusElement` for regular views).
    func find(authoredId name: String) -> (owner: UInt32, item: SvgInteractiveItem)? {
        var best: (owner: UInt32, item: SvgInteractiveItem)?
        for entry in entryByNode.values where entry.item.authoredId == name {
            if best == nil || entry.item.node < best!.item.node {
                best = entry
            }
        }
        return best
    }
}

extension Presenter {
    /// Owning `svg` view and metadata for rendered interactive SVG element `id`.
    func svgFocusItem(_ id: UInt32) -> (owner: NodeView, item: SvgInteractiveItem)? {
        guard let entry = svgFocus.entry(for: id), let owner = views[entry.owner] else { return nil }
        return (owner, entry.item)
    }

    /// Rendered interactive SVG elements in `owner`, in document order.
    func svgInteractiveItems(in owner: NodeView) -> [SvgInteractiveItem] {
        guard owner.kind == "svg" else { return [] }
        return svgFocus.items(in: owner.id)
    }

    /// Transformed bounding box of rendered SVG element `node` in `owner`'s coordinates.
    func svgItemBounds(owner: NodeView, node: UInt32) -> CGRect? {
        svg?.itemBounds(owner.id, node: node)
    }

    /// Show or clear the shape-following focus ring overlay on `owner`'s SVG scene.
    func setSvgFocusRing(owner: NodeView, node: UInt32?) {
        guard let node, !owner.outlineNone else {
            svg?.setFocusRing(owner.id, node: nil, dark: owner.drawsDark, accent: nil)
            return
        }
        let accent: CGColor?
        #if os(macOS)
        var resolved: CGColor?
        owner.effectiveAppearance.performAsCurrentDrawingAppearance {
            resolved = NSColor.keyboardFocusIndicatorColor.cgColor
        }
        accent = resolved ?? NSColor.keyboardFocusIndicatorColor.cgColor
        #elseif os(tvOS)
        accent = UIColor.systemBlue.cgColor
        #else
        accent = owner.tintColor.resolvedColor(with: owner.traitCollection).cgColor
        #endif
        svg?.setFocusRing(owner.id, node: node, dark: owner.drawsDark, accent: accent)
    }
}
#endif
