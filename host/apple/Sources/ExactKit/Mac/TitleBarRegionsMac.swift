// AppKit gives the window server a titled full-size-content window's title bar
// as a moving region, excluding visible enabled `NSControl`s that accept first
// responder (LLP 1039 D8). `TitleBarRegionsHost` keeps one invisible, non-drawing,
// hit-test-transparent `NSControl` behind the page over each visible clipped
// rectangle of an `app-region="no-drag"` box intersecting the title-bar band,
// minus any nested `app-region="drag"` descendant, so `no-drag` regions take
// their own drags and clicks without stealing clicks, focus or accessibility.
#if os(macOS)
import AppKit

private final class TitleBarNoDragCutout: NSControl {
    override init(frame: NSRect) {
        super.init(frame: frame)
        isEnabled = true
        focusRingType = .none
        setAccessibilityHidden(true)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("init(coder:) is not used") }

    override var acceptsFirstResponder: Bool { true }
    override var canBecomeKeyView: Bool { false }
    override var isOpaque: Bool { false }
    override var wantsUpdateLayer: Bool { true }
    override var mouseDownCanMoveWindow: Bool { false }
    override func updateLayer() {}
    override func draw(_ dirtyRect: NSRect) {}
    override func hitTest(_ point: NSPoint) -> NSView? { nil }
    override func isAccessibilityElement() -> Bool { false }
    override func accessibilityChildren() -> [Any]? { [] }
}

package final class TitleBarNoDragHost: NSView {
    override init(frame: NSRect) {
        super.init(frame: frame)
        clipsToBounds = true
        autoresizingMask = [.width, .height]
        setAccessibilityHidden(true)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("init(coder:) is not used") }

    package override var isOpaque: Bool { false }
    package override var wantsUpdateLayer: Bool { true }
    package override func updateLayer() {}
    package override func draw(_ dirtyRect: NSRect) {}
    package override func hitTest(_ point: NSPoint) -> NSView? { nil }
    package override func isAccessibilityElement() -> Bool { false }
    package override func accessibilityChildren() -> [Any]? { [] }
}

package final class TitleBarRegionsHost {
    private final class Slot {
        weak var container: NSView?
        let host = TitleBarNoDragHost(frame: .zero)
        var cutouts: [TitleBarNoDragCutout] = []
        var rects: [NSRect] = []
        var windowRects: [NSRect] = []
        init(_ container: NSView) { self.container = container }
    }

    private weak var presenter: Presenter?
    private var noDragNodes: Set<UInt32> = []
    private var dragNodes: Set<UInt32> = []
    private var slots: [ObjectIdentifier: Slot] = [:]
    private var needsWindowDisplay = false
    private var syncQueued = false

    init(_ presenter: Presenter) { self.presenter = presenter }

    func note(_ view: NodeView) {
        updateMembership(view.id, region: view.style["app_region"]?.string)
    }

    func styleChanged(_ id: UInt32, from old: NodeStyle, to next: NodeStyle) {
        let prev = old["app_region"]?.string, cur = next["app_region"]?.string
        guard prev != cur else { return }
        updateMembership(id, region: cur)
    }

    func forget(all ids: Set<UInt32>) {
        guard !noDragNodes.isEmpty || !dragNodes.isEmpty else { return }
        noDragNodes.subtract(ids)
        dragNodes.subtract(ids)
    }

    func reset() {
        noDragNodes.removeAll()
        dragNodes.removeAll()
        clearAllSlots()
    }

    func windowLeaving(_ window: NSWindow?) {
        guard !slots.isEmpty else { return }
        clearAllSlots()
    }

    func inspectionOwns(_ view: NSView) -> Bool {
        slots.values.contains { $0.host === view }
    }

    /// Something may have moved: a node laid out or moved to a window, a scroll, a transform. One
    /// AppKit layout pass lays out every new or resized node, so this queues one sync on the main
    /// queue instead of syncing for each, and AppKit reads the cutouts in the display cycle after it.
    /// A direct `sync()` (a batch's end, the window's geometry) takes a queued one.
    func geometryChanged() {
        guard let presenter, !presenter.applying, !syncQueued, !noDragNodes.isEmpty || !slots.isEmpty else { return }
        syncQueued = true
        DispatchQueue.main.async { [weak self] in
            guard let self, syncQueued, self.presenter?.applying != true else { return }
            sync()
        }
    }

    #if EXACT_INSPECT
    /// Ensures AppKit has re-reckoned the window's moving region after any cutout
    /// change before reading `TitleBarAreaMac.windowServerMoves`.
    func flushForInspection(in window: NSWindow) {
        sync()
        guard needsWindowDisplay else { return }
        needsWindowDisplay = false
        window.displayIfNeeded()
    }
    #endif

    func sync() {
        syncQueued = false
        guard let presenter else { clearAllSlots(); return }
        guard !noDragNodes.isEmpty || !slots.isEmpty else { return }
        guard let exactView = presenter.session?.view, let window = exactView.window,
              window.styleMask.contains(.titled), window.styleMask.contains(.fullSizeContentView),
              !window.styleMask.contains(.fullScreen) else {
            clearAllSlots()
            return
        }
        let bandMinY = window.contentLayoutRect.maxY
        let bandMaxY = max(window.frame.height, window.contentView?.bounds.maxY ?? window.frame.height)
        let titleBand = NSRect(x: 0, y: bandMinY, width: window.frame.width, height: max(0, bandMaxY - bandMinY))
        guard titleBand.width > 0.5, titleBand.height > 0.5 else { clearAllSlots(); return }

        var deadNoDrag: [UInt32] = []
        var deadDrag: [UInt32] = []
        var activeDrag: [(node: NodeView, rect: NSRect)] = []
        var collectedDrag = Set<UInt32>()
        func addDrag(for node: NodeView, source: NodeView) {
            let container: NSView = presenter.navigation.stackSplit.pane(holding: node) ?? exactView
            guard container.window === window,
                  let rect = visibleRect(of: node, in: window, container: container, presenter: presenter, titleBand: titleBand) else { return }
            activeDrag.append((source, rect))
        }
        for id in dragNodes {
            guard let node = presenter.views[id] else { deadDrag.append(id); continue }
            guard node.window === window, !node.isHiddenOrHasHiddenAncestor, !node.inert else { continue }
            if !node.cssVisibilityHidden, node.style["pointer_events"]?.string != "none" {
                if collectedDrag.insert(node.id).inserted { addDrag(for: node, source: node) }
            } else {
                collectInteractiveDescendants(under: node, root: node, in: window, presenter: presenter, collected: &collectedDrag, add: addDrag)
            }
        }
        if !deadDrag.isEmpty { dragNodes.subtract(deadDrag) }

        var byContainer: [ObjectIdentifier: (container: NSView, rects: [(local: NSRect, window: NSRect)])] = [:]
        func addCutouts(for node: NodeView, source: NodeView) {
            let container: NSView = presenter.navigation.stackSplit.pane(holding: node) ?? exactView
            guard container.window === window else { return }
            guard let windowRect = visibleRect(of: node, in: window, container: container, presenter: presenter, titleBand: titleBand) else { return }
            var pieces = [windowRect]
            for drag in activeDrag where drag.node !== node && isAuthoredDescendant(drag.node, of: source, in: presenter) {
                pieces = pieces.flatMap { subtract($0, minus: drag.rect) }
                if pieces.isEmpty { break }
            }
            guard !pieces.isEmpty else { return }
            let key = ObjectIdentifier(container)
            var entry = byContainer[key] ?? (container, [])
            for piece in pieces {
                let local = container.convert(piece, from: nil).intersection(container.bounds)
                guard !local.isNull, local.width > 0.5, local.height > 0.5 else { continue }
                entry.rects.append((local, container.convert(local, to: nil)))
            }
            if !entry.rects.isEmpty { byContainer[key] = entry }
        }

        var collected = Set<UInt32>()
        for id in noDragNodes {
            guard let node = presenter.views[id] else { deadNoDrag.append(id); continue }
            guard node.window === window, !node.isHiddenOrHasHiddenAncestor, !node.inert else { continue }
            if !node.cssVisibilityHidden, node.style["pointer_events"]?.string != "none" {
                if collected.insert(node.id).inserted { addCutouts(for: node, source: node) }
            } else {
                collectInteractiveDescendants(under: node, root: node, in: window, presenter: presenter, collected: &collected, add: addCutouts)
            }
        }
        if !deadNoDrag.isEmpty { noDragNodes.subtract(deadNoDrag) }

        // A `position: fixed` descendant lifted out of a `no-drag` ancestor outside the
        // title bar can still lie inside the title bar on its own.
        for id in presenter.fixedOverlay.liftedIDs where !collected.contains(id) {
            guard let node = presenter.views[id], node.window === window,
                  !node.isHiddenOrHasHiddenAncestor, !node.inert,
                  !node.cssVisibilityHidden, node.style["pointer_events"]?.string != "none" else { continue }
            guard let source = nearestAuthoredRegionNode(of: node, in: presenter),
                  source.style["app_region"]?.string == "no-drag" else { continue }
            if collected.insert(id).inserted { addCutouts(for: node, source: source) }
        }

        for (key, slot) in Array(slots) where byContainer[key] == nil || slot.container !== byContainer[key]?.container {
            teardown(slot)
            slots.removeValue(forKey: key)
        }

        for (key, desired) in byContainer {
            let ordered = desired.rects.sorted {
                if abs($0.window.minX - $1.window.minX) > 0.25 { return $0.window.minX < $1.window.minX }
                if abs($0.window.minY - $1.window.minY) > 0.25 { return $0.window.minY < $1.window.minY }
                if abs($0.window.width - $1.window.width) > 0.25 { return $0.window.width < $1.window.width }
                return $0.window.height < $1.window.height
            }
            let slot = slots[key] ?? {
                let made = Slot(desired.container)
                slots[key] = made
                return made
            }()
            apply(ordered.map(\.local), windowRects: ordered.map(\.window), to: slot, in: desired.container)
        }
    }

    private func updateMembership(_ id: UInt32, region: String?) {
        switch region {
        case "no-drag":
            noDragNodes.insert(id)
            dragNodes.remove(id)
        case "drag":
            dragNodes.insert(id)
            noDragNodes.remove(id)
        default:
            noDragNodes.remove(id)
            dragNodes.remove(id)
        }
    }

    private func clearAllSlots() {
        guard !slots.isEmpty else { return }
        for slot in slots.values { teardown(slot) }
        slots.removeAll()
    }

    private func teardown(_ slot: Slot) {
        let hadCutouts = !slot.cutouts.isEmpty
        for cutout in slot.cutouts {
            cutout.isHidden = true
            cutout.removeFromSuperview()
        }
        slot.cutouts.removeAll()
        slot.rects.removeAll()
        slot.windowRects.removeAll()
        slot.host.isHidden = true
        slot.host.removeFromSuperview()
        if hadCutouts { needsWindowDisplay = true }
    }

    private func apply(_ rects: [NSRect], windowRects: [NSRect], to slot: Slot, in container: NSView) {
        let mounted = slot.host.superview === container
        if !mounted {
            slot.host.frame = container.bounds
            slot.host.isHidden = false
            container.addSubview(slot.host, positioned: .below, relativeTo: nil)
        } else if slot.host.frame != container.bounds {
            slot.host.frame = container.bounds
        }
        if mounted, rectsClose(slot.rects, rects), rectsClose(slot.windowRects, windowRects) { return }

        while slot.cutouts.count > rects.count {
            let extra = slot.cutouts.removeLast()
            extra.isHidden = true
            extra.removeFromSuperview()
        }
        for (i, rect) in rects.enumerated() {
            if i < slot.cutouts.count {
                let cutout = slot.cutouts[i]
                cutout.frame = rect
                cutout.isHidden = false
            } else {
                let cutout = TitleBarNoDragCutout(frame: rect)
                slot.host.addSubview(cutout)
                slot.cutouts.append(cutout)
            }
        }
        // AppKit re-reckons the window-moving region when a view under the title bar
        // hides or shows, not on frame edits alone (LLP 1039 D8).
        slot.host.isHidden = true
        slot.host.isHidden = false
        slot.rects = rects
        slot.windowRects = windowRects
        needsWindowDisplay = true
    }

    private func collectInteractiveDescendants(under parent: NodeView, root: NodeView, in window: NSWindow,
                                             presenter: Presenter, collected: inout Set<UInt32>,
                                             add: (NodeView, NodeView) -> Void) {
        for childID in presenter.chrome.childIDs(of: parent.id) {
            guard let child = presenter.views[childID], child.window === window,
                  !child.isHidden, !child.inert, child.style["app_region"] == nil else { continue }
            if !child.cssVisibilityHidden, child.style["pointer_events"]?.string != "none" {
                if collected.insert(child.id).inserted { add(child, root) }
            } else {
                collectInteractiveDescendants(under: child, root: root, in: window, presenter: presenter, collected: &collected, add: add)
            }
        }
    }

    private func nearestAuthoredRegionNode(of node: NodeView, in presenter: Presenter) -> NodeView? {
        var cur: NodeView? = node
        while let up = cur {
            if up.style["app_region"] != nil { return up }
            cur = presenter.fixedOverlay.authoredParent(of: up) ?? up.nodeSuperview
        }
        return nil
    }

    private func isAuthoredDescendant(_ node: NodeView, of ancestor: NodeView, in presenter: Presenter) -> Bool {
        var cur = presenter.fixedOverlay.authoredParent(of: node) ?? node.nodeSuperview
        while let up = cur {
            if up === ancestor { return true }
            cur = presenter.fixedOverlay.authoredParent(of: up) ?? up.nodeSuperview
        }
        return false
    }

    private func visibleRect(of node: NodeView, in window: NSWindow, container: NSView,
                             presenter: Presenter, titleBand: NSRect) -> NSRect? {
        var local = node.hitBounds
        if let clip = node.presentedClipPath {
            local = local.intersection(clip.boundingBoxOfPath)
        }
        guard !local.isNull, local.width > 0.5, local.height > 0.5 else { return nil }

        var drawn = node.drawnRect(local)
        guard isFiniteRect(drawn) else { return nil }

        var cur: NodeView? = node
        while let ancestor = cur {
            if ancestor.hasSingularTransform || ancestor.hidesBack() { return nil }
            if ancestor !== node {
                if let clip = ancestor.presentedClipPath {
                    drawn = drawn.intersection(ancestor.drawnRect(clip.boundingBoxOfPath))
                }
                if ancestor.overflowClips {
                    if ancestor.clipsOneAxis {
                        drawn = intersectOneAxisClip(drawn, with: ancestor)
                    } else {
                        drawn = drawn.intersection(ancestor.drawnRect(ancestor.clipBox?.frame ?? ancestor.overflowPaddingBox))
                    }
                }
                if let scroll = ancestor.scroll, node.isDescendant(of: scroll) {
                    let clip = scroll.contentView
                    drawn = drawn.intersection(ancestor.drawnRect(ancestor.convert(clip.bounds, from: clip)))
                }
                guard !drawn.isNull, isFiniteRect(drawn), drawn.width > 0.5, drawn.height > 0.5 else { return nil }
            }
            cur = ancestor.nodeSuperview
        }

        if node.isDescendant(of: presenter.viewport) {
            let clip = presenter.viewport.contentView
            drawn = drawn.intersection(clip.convert(clip.bounds, to: nil))
        }
        drawn = drawn.intersection(container.convert(container.visibleRect, to: nil))
        drawn = drawn.intersection(titleBand)
        guard !drawn.isNull, isFiniteRect(drawn), drawn.width > 0.5, drawn.height > 0.5 else { return nil }
        return drawn
    }

    private func intersectOneAxisClip(_ windowRect: NSRect, with ancestor: NodeView) -> NSRect {
        let edge = ancestor.overflowPaddingBox
        let corners = [
            NSPoint(x: windowRect.minX, y: windowRect.minY), NSPoint(x: windowRect.maxX, y: windowRect.minY),
            NSPoint(x: windowRect.maxX, y: windowRect.maxY), NSPoint(x: windowRect.minX, y: windowRect.maxY),
        ].map { ancestor.descend($0) }
        guard corners.allSatisfy({ $0.x.isFinite && $0.y.isFinite && abs($0.x) < 1e8 && abs($0.y) < 1e8 }) else { return .null }
        let xs = corners.map(\.x), ys = corners.map(\.y)
        var local = NSRect(x: xs.min()!, y: ys.min()!, width: xs.max()! - xs.min()!, height: ys.max()! - ys.min()!)
        if ancestor.style["overflow_x"]?.string == "clip" {
            let lo = max(local.minX, edge.minX), hi = min(local.maxX, edge.maxX)
            guard hi > lo else { return .null }
            local = NSRect(x: lo, y: local.minY, width: hi - lo, height: local.height)
        } else {
            let lo = max(local.minY, edge.minY), hi = min(local.maxY, edge.maxY)
            guard hi > lo else { return .null }
            local = NSRect(x: local.minX, y: lo, width: local.width, height: hi - lo)
        }
        return windowRect.intersection(ancestor.drawnRect(local))
    }

    private func subtract(_ rect: NSRect, minus hole: NSRect) -> [NSRect] {
        let cut = rect.intersection(hole)
        guard !cut.isNull, cut.width > 0.5, cut.height > 0.5 else { return [rect] }
        var out: [NSRect] = []
        if cut.maxY < rect.maxY - 0.5 { out.append(NSRect(x: rect.minX, y: cut.maxY, width: rect.width, height: rect.maxY - cut.maxY)) }
        if rect.minY < cut.minY - 0.5 { out.append(NSRect(x: rect.minX, y: rect.minY, width: rect.width, height: cut.minY - rect.minY)) }
        if rect.minX < cut.minX - 0.5 { out.append(NSRect(x: rect.minX, y: cut.minY, width: cut.minX - rect.minX, height: cut.height)) }
        if cut.maxX < rect.maxX - 0.5 { out.append(NSRect(x: cut.maxX, y: cut.minY, width: rect.maxX - cut.maxX, height: cut.height)) }
        return out
    }

    private func rectsClose(_ a: [NSRect], _ b: [NSRect]) -> Bool {
        guard a.count == b.count else { return false }
        for (l, r) in zip(a, b) {
            if abs(l.minX - r.minX) > 0.25 || abs(l.minY - r.minY) > 0.25
                || abs(l.width - r.width) > 0.25 || abs(l.height - r.height) > 0.25 { return false }
        }
        return true
    }

    private func isFiniteRect(_ r: NSRect) -> Bool {
        r.origin.x.isFinite && r.origin.y.isFinite && r.width.isFinite && r.height.isFinite
    }
}
#endif
