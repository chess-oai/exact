#if os(macOS)
import AppKit

// The pointer's hover on the Mac, beside `Presenter.setHoverPath`: a native
// module's, and a node's `:hover` look (LLP 1121 D8), which every node under
// the pointer that has one shows at once, with no runner round trip and
// whether or not it hears `hover`.
extension Presenter {
    /// Native-module hover dispatch uses the same ancestor coverage.
    package func hover(_ view: NodeView, _ over: Bool) {
        guard views[view.id] === view else { return }
        if over {
            var path: [NodeView] = []
            var current: NSView? = view
            while let node = current {
                if let node = node as? NodeView { path.append(node) }
                current = node.superview
            }
            setHoverPath(path)
        } else {
            setHoverPath(hoveredNodes.filter { !$0.isDescendant(of: view) })
        }
    }
    /// Whether the pointer rests over `node` (or a node inside it) now, by a
    /// live hit test, as a held hover takes it (HeldState.swift); nil with
    /// no resting pointer to ask (a button held down).
    func pointerOver(_ node: NodeView) -> Bool? {
        guard pointerHeld == nil, pointerSource == nil else { return nil }
        guard let resting = restingPointer(), let content = resting.window.contentView,
              let hit = TableRowCell.whatIsThere({ content.hitTest(content.superview?.convert(resting.point, from: nil) ?? resting.point) }) else { return false }
        return MainActor.assumeIsolated { HeldState.within(hit, node) }
    }
    /// A button going down (the window's monitor, ExactViewMac): a held node
    /// it lands on or in lets its hold go (HeldState.swift). Its hit is what
    /// the hover path and the driver's aim see, a pressable table row's own
    /// views where AppKit's hit test gives the table (`TableRowCell.whatIsThere`).
    func heldPointerDown(_ event: NSEvent) {
        guard let content = event.window?.contentView else { return }
        let hit = TableRowCell.whatIsThere { content.hitTest(content.superview?.convert(event.locationInWindow, from: nil) ?? event.locationInWindow) }
        MainActor.assumeIsolated { HeldState.input(at: hit) }
    }
    /// Authored ancestor nodes from `leaf` up (`eventParent`), innermost first.
    func authoredPath(from leaf: NodeView?) -> [NodeView] {
        var path: [NodeView] = []
        var view: NSView? = leaf
        while let current = view {
            if let node = current as? NodeView { path.append(node) }
            view = eventParent(of: current)
        }
        return path
    }
    /// The `:hover` looks of the hover path `path` (innermost first, every
    /// ancestor): on for those that have one and show, off for the rest.
    func hoverLooks(_ path: [NodeView]) {
        MainActor.assumeIsolated { HeldState.hovered(path) } // the pointer coming over a held hover's node or leaving it lets it go (HeldState.swift)
        let next = path.filter {
            // In the page, or in a sheet's or a popover's own window (`trackPointer`).
            views[$0.id] === $0 && $0.window != nil && !$0.inert && !$0.isHiddenOrHasHiddenAncestor
                && !$0.dropsNativeSelectLooks() && NodeView.look("hover", in: $0.style) != nil
        }
        for held in lookHovered {
            if let view = held.view, !next.contains(where: { $0 === view }) { view.lookState(hovered: false) }
        }
        for view in next { view.lookState(hovered: true) }
        lookHovered = next.map { WeakNodeView(view: $0) }
    }

    /// Pointerenter/leave cover a node's subtree, including visible overflow.
    /// Only the hit's ancestors enter; overlapping tracking rectangles do not
    /// give their occluded owners a separate hover.
    func setHoverPath(_ nodes: [NodeView], inline: UInt32? = nil, svg svgPath: [UInt32] = [], svgOwner: UInt32? = nil) {
        if applying { afterBatch { [weak self] in self?.setHoverPath(nodes, inline: inline, svg: svgPath, svgOwner: svgOwner) }; return }
        hoverTransition &+= 1
        inlineHoverTransition &+= 1 // cancel an inline enter awaiting its leave callback
        let generation = hoverTransition
        defer { if hoverTransition == generation { hoverLooks(nodes) } } // LLP 1121 D8 (HoverMac.swift)
        func eligible(_ node: NodeView) -> Bool {
            views[node.id] === node
                && (node.isDescendant(of: viewport) || blocks.pagePane(holding: node) != nil || node.window.map { hosts($0) } == true)
                && !node.inert && !node.isHiddenOrHasHiddenAncestor && node.handlers.contains("hover")
        }
        let next = nodes.filter(eligible)
        if hoveredInline != inline {
            hoverInline(nil)
            guard hoverTransition == generation else { return }
        }
        leaveSvgHover(keeping: hoveredSvgOwner == svgOwner ? svgPath : [], generation: generation)
        guard hoverTransition == generation else { return }
        for node in hoveredNodes where !next.contains(where: { $0 === node }) {
            guard hoveredNodes.contains(where: { $0 === node }) else { continue }
            hoveredNodes.removeAll { $0 === node }; hovered = hoveredNodes.first
            send(node.id) { [self] in
                guard hoverTransition == generation else { return }
                onHover?(node.id, false)
            }
            guard !resetting, hoverTransition == generation else { return }
        }
        for node in next.reversed() where !hoveredNodes.contains(where: { $0 === node }) {
            guard eligible(node) else { continue }
            hoveredNodes.insert(node, at: 0); hovered = hoveredNodes.first
            send(node.id) { [self] in
                guard hoverTransition == generation, eligible(node) else { return }
                onHover?(node.id, true)
            }
            guard hoverTransition == generation else { return }
        }
        hoveredNodes.removeAll { !eligible($0) }; hovered = hoveredNodes.first
        guard hoverTransition == generation else { return }
        enterSvgHover(svgPath, owner: svgOwner, generation: generation)
        guard hoverTransition == generation else { return }
        if let inline, inlineEnabled(inline) { hoverInline(inline) }
    }

    /// Leave hovered SVG elements (innermost first) not present in `kept`.
    func leaveSvgHover(keeping kept: [UInt32], generation: UInt64) {
        for id in hoveredSvg where !kept.contains(id) {
            guard hoveredSvg.contains(id) else { continue }
            hoveredSvg.removeAll { $0 == id }
            if hoveredSvg.isEmpty { hoveredSvgOwner = nil }
            guard !resetting, hoverTransition == generation else { return }
            onHover?(id, false)
            guard !resetting, hoverTransition == generation else { return }
        }
    }

    /// Enter SVG elements (outermost first) not yet hovered under `owner`.
    func enterSvgHover(_ path: [UInt32], owner: UInt32?, generation: UInt64) {
        guard let owner, !path.isEmpty, let view = views[owner] else { return }
        func svgEligible(_ element: UInt32) -> Bool {
            views[owner] === view
                && (view.isDescendant(of: viewport) || blocks.pagePane(holding: view) != nil || view.window.map { hosts($0) } == true)
                && !view.inert && !view.isHiddenOrHasHiddenAncestor
                && svg?.containsHover(owner, element: element) == true
        }
        for id in path.reversed() where !hoveredSvg.contains(id) {
            guard !resetting, hoverTransition == generation, svgEligible(id) else { continue }
            hoveredSvg.insert(id, at: 0)
            hoveredSvgOwner = owner
            onHover?(id, true)
            guard hoverTransition == generation else { return }
        }
        hoveredSvg.removeAll { !svgEligible($0) }
        if hoveredSvg.isEmpty { hoveredSvgOwner = nil }
    }

    /// Clear any active hover and dynamic cursor owned by views in `window`
    /// (for example a closing sheet or popover).
    func clearHover(in window: NSWindow?) {
        guard let window else { return }
        let heldPointer = agentPointerWindow === window || pointerWindow === window
        if agentPointerWindow === window { setAgentPointer(nil) }
        if pointerWindow === window { pointerWindow = nil }
        if heldPointer { cancelFollowWake() }
        let svgInWindow = hoveredSvgOwner.flatMap { views[$0]?.window } === window
        let boxInWindow = hoveredNodes.contains { $0.window === window }
        let inlineInWindow = hoveredInline.flatMap { inlineOwners[$0]?.owner }.flatMap { views[$0]?.window } === window
        if svgInWindow || boxInWindow || inlineInWindow { setHoverPath([]) }
        if heldPointer || svgInWindow || boxInWindow || inlineInWindow {
            pointerCursor(over: nil, at: .zero)
        }
    }
}

extension NodeView {
    /// Out-of-box hit on an unclipped SVG scene (`overflow: visible`).
    func svgOverflowHit(_ local: NSPoint) -> NSView? {
        guard kind == "svg", hasSvgScene, !clipsToBounds else { return nil }
        let box = surface?.frame ?? ownBox
        let outsideX = local.x < box.minX || local.x >= box.maxX
        let outsideY = local.y < box.minY || local.y >= box.maxY
        guard outsideX || outsideY else { return nil }
        if clipsOneAxis, !oneAxisClipContains(local) { return nil }
        if outsideX && (style["overflow_x"]?.string ?? "visible") != "visible" { return nil }
        if outsideY && (style["overflow_y"]?.string ?? "visible") != "visible" { return nil }
        return presenter?.svg?.hits(id, at: local) == true ? self : nil
    }

    /// Whether an explicit `at` point is valid for `self`: inside its displayed box `whole`,
    /// or on an unclipped SVG shape whose overflowing hit reaches `self` through clips.
    func acceptsAgentPoint(_ windowPoint: NSPoint, in window: NSWindow, whole: CGRect, viewportAt: CGPoint) -> Bool {
        if whole.contains(viewportAt) { return true }
        guard kind == "svg", svgOverflowHit(local(windowPoint)) != nil else { return false }
        guard let hit = Presenter.node(at: windowPoint, in: window) else { return false }
        return hit === self || hit.isDescendant(of: self)
    }

    /// Tracking rect covering overflowing SVG paint when an unclipped scene
    /// draws past `bounds`; `nil` when `bounds` already holds the scene.
    func svgOverflowTrackingRect() -> NSRect? {
        guard kind == "svg", hasSvgScene, !clipsToBounds,
              let painted = presenter?.svg?.paintedBounds(id) else { return nil }
        let visibleX = (style["overflow_x"]?.string ?? "visible") == "visible"
        let visibleY = (style["overflow_y"]?.string ?? "visible") == "visible"
        guard visibleX || visibleY else { return nil }
        var rect = painted
        if !visibleX {
            let minX = max(rect.minX, bounds.minX), maxX = min(rect.maxX, bounds.maxX)
            rect = NSRect(x: minX, y: rect.minY, width: max(0, maxX - minX), height: rect.height)
        }
        if !visibleY {
            let minY = max(rect.minY, bounds.minY), maxY = min(rect.maxY, bounds.maxY)
            rect = NSRect(x: rect.minX, y: minY, width: rect.width, height: max(0, maxY - minY))
        }
        guard !rect.isEmpty else { return nil }
        let combined = bounds.union(rect)
        return combined == bounds ? nil : combined
    }

    /// The tracking area a `hover` handler or per-shape SVG cursor needs (LLP 1005 §3,
    /// LLP 1055.000 D17), kept while the node, an inline run, or an SVG shape wants it.
    func syncHoverTracking() {
        let wantsSvgCursor = hasSvgShapeCursor
        let wants = wantsSvgCursor || handlers.contains("hover") || handlers.contains("pointermove")
            || inlineText.contains(where: { $0.handlers.contains("hover") })
            || (kind == "svg" && presenter?.svg?.hasHover(id) == true)
        let overflowRect = wants ? svgOverflowTrackingRect() : nil
        var options: NSTrackingArea.Options = [.mouseEnteredAndExited, .mouseMoved, .activeInKeyWindow]
        if overflowRect == nil { options.insert(.inVisibleRect) }
        if wantsSvgCursor { options.insert(.cursorUpdate) }
        let areaRect = overflowRect ?? .zero
        if wants, tracking?.options != options || tracking?.rect != areaRect {
            if let t = tracking { removeTrackingArea(t) }
            let t = NSTrackingArea(rect: areaRect, options: options, owner: self, userInfo: nil)
            addTrackingArea(t)
            tracking = t
        } else if !wants, let t = tracking {
            removeTrackingArea(t)
            tracking = nil
        }
    }
}
#endif
