// LLP 1077 §5 on UIKit: what iOS draws that CSS has no name for. Smart
// Invert leaving a node's pixels alone (D18), a scroll container's edge
// effect (D16, iOS 26), the iPad pointer's effect over a node (D17), and
// a text's numerals rolling as they change (D15).
#if os(iOS) || os(tvOS)
import ObjectiveC
import UIKit

extension NodeView {
    /// Everything here a style change can move.
    func applyAffordances() {
        // D18: images, video and canvases are left alone under `auto`.
        let invert = style["smart_invert"]?.string ?? "auto"
        let ignores = invert == "ignore" || ["image", "video", "canvas"].contains(kind)
        if accessibilityIgnoresInvertColors != ignores { accessibilityIgnoresInvertColors = ignores }
        if let sv = scrollView { applyScrollEdge(sv) }
        applyHoverEffect()
    }

    /// D16, LLP 1123 D14: the edge effect where content meets a bar, a style
    /// and a visibility per edge, as UIKit holds them.
    func applyScrollEdge(_ sv: UIScrollView) {
        guard #available(iOS 26.0, tvOS 26.0, *) else { return }
        for (effect, edge) in [(sv.topEdgeEffect, UIRectEdge.top), (sv.leftEdgeEffect, .left),
                               (sv.bottomEdgeEffect, .bottom), (sv.rightEdgeEffect, .right)] {
            let hidden = edgeEffectHidden(edge), style = edgeEffectStyle(edge)
            if effect.isHidden != hidden { effect.isHidden = hidden }
            if effect.style != style { effect.style = style }
        }
    }

    /// Whether the scroller hides its edge effect on the physical `edge`
    /// (LLP 1123 D14): where `-exact-scroll-edge-effect-hidden` names it,
    /// physically or by `start` or `end`.
    package func edgeEffectHidden(_ edge: UIRectEdge) -> Bool {
        guard style["scroll_edge_effect_hidden"] != nil else { return false }
        return edgeName("scroll_edge_effect_hidden", edge) != nil
    }

    /// The scroller's edge effect style on the physical `edge` (D14): an edge in
    /// its soft set is soft, one in its hard set hard, and one in neither `automatic`;
    /// an edge one set names by `start` or `end` and the other by `left` or `right`
    /// takes the first set's style, and one in both alike is hard.
    @available(iOS 26.0, tvOS 26.0, *)
    private func edgeEffectStyle(_ edge: UIRectEdge) -> UIScrollEdgeEffect.Style {
        guard style["scroll_edge_effect_soft"] != nil || style["scroll_edge_effect_hard"] != nil else {
            return .automatic
        }
        let soft = edgeName("scroll_edge_effect_soft", edge), hard = edgeName("scroll_edge_effect_hard", edge)
        if soft == .logical, hard != .logical { return .soft }
        return hard != nil ? .hard : soft != nil ? .soft : .automatic
    }

    /// Whether the box sets any aspect of its edge effect (LLP 1123 D14).
    package var setsEdgeEffect: Bool {
        ["scroll_edge_effect_soft", "scroll_edge_effect_hard", "scroll_edge_effect_hidden"]
            .contains { style[$0] != nil }
    }

    /// How the `<edges>` row `key` names the physical `edge` (D13, D14: bits
    /// for top, right, bottom, left, start and end): by `start` or `end`,
    /// resolved against the box's direction, physically, or not at all.
    func edgeName(_ key: String, _ edge: UIRectEdge) -> EdgeName? {
        let bits = Int(style[key]?.number ?? 0)
        let rtl = (style["direction"]?.string ?? presenter?.documentDirection) == "rtl"
        let start = rtl ? UIRectEdge.right : .left, end = rtl ? UIRectEdge.left : .right
        if edge == start && bits & 16 != 0 || edge == end && bits & 32 != 0 { return .logical }
        let physical = edge == .top ? 1 : edge == .right ? 2 : edge == .bottom ? 4 : edge == .left ? 8 : 0
        return bits & physical != 0 ? .physical : nil
    }

    /// D17: a pointer interaction whose style is the node's effect.
    private func applyHoverEffect() {
        // tvOS has no pointer interactions.
        #if !os(tvOS)
        let effect = style["hover_effect"]?.string ?? "auto"
        // Only the interaction this row added: a native hatch's stays.
        let ours = interactions.compactMap { $0 as? UIPointerInteraction }.first { $0.delegate is HoverEffect }
        guard effect != "auto", effect != "none" else {
            if let ours { removeInteraction(ours) }
            return
        }
        let delegate = HoverEffect.of(self)
        delegate.effect = effect
        if ours == nil { addInteraction(UIPointerInteraction(delegate: delegate)) }
        #endif
    }
}

#if !os(tvOS)
/// The pointer's style over one node (D17), kept on the node.
final class HoverEffect: NSObject, UIPointerInteractionDelegate {
    var effect = "auto"
    private static var key = 0
    static func of(_ view: UIView) -> HoverEffect {
        if let h = objc_getAssociatedObject(view, &key) as? HoverEffect { return h }
        let h = HoverEffect()
        objc_setAssociatedObject(view, &key, h, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
        return h
    }
    func pointerInteraction(_ interaction: UIPointerInteraction, styleFor region: UIPointerRegion) -> UIPointerStyle? {
        guard let view = interaction.view, view.window != nil else { return nil }
        let preview = UITargetedPreview(view: view)
        switch effect {
        case "highlight": return UIPointerStyle(effect: .highlight(preview))
        case "lift": return UIPointerStyle(effect: .lift(preview))
        case "hover": return UIPointerStyle(effect: .hover(preview))
        default: return nil
        }
    }
}
#endif

/// D15: a paragraph whose text changed under `-exact-content-transition: numeric`
/// rolls the way SwiftUI's numeric text does: a rising number comes in from
/// above, a falling one (and any `numeric-countdown`) from below. The whole
/// line rolls: the raster is one picture.
enum NumeralRoll {
    private static var key = 0
    static func forget(_ ink: CALayer, node: NodeView? = nil) {
        if let specs = node?.specs, !specs.hasNumeralRoll { return }
        node?.specs?.hasNumeralRoll = false
        objc_setAssociatedObject(ink, &key, nil, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
        ink.removeAnimation(forKey: kCATransition)
    }
    /// Answers the roll it began, for the layer of the text's HDR shadow,
    /// which rolls with it (`CALayer.applyTextCast`).
    @discardableResult
    static func roll(_ ink: CALayer, node: NodeView) -> CATransition? {
        let mode = node.style["content_transition"]?.string ?? "none"
        guard mode != "none" else {
            if node.specs?.hasNumeralRoll == true { forget(ink, node: node) }
            return nil
        }
        let text = node.props["text"] ?? node.inlineText.map(\.text).joined()
        let last = objc_getAssociatedObject(ink, &key) as? String
        node.textMore.hasNumeralRoll = true
        objc_setAssociatedObject(ink, &key, text, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
        guard let last, last != text, ink.contents != nil, !UIAccessibility.isReduceMotionEnabled else { return nil }
        let roll = CATransition()
        roll.type = .push
        let down = mode == "numeric-countdown" || leadingNumber(text) < leadingNumber(last)
        roll.subtype = down ? .fromBottom : .fromTop
        roll.duration = 0.3
        roll.timingFunction = CAMediaTimingFunction(name: .easeInEaseOut)
        // Core Animation files every transition under `kCATransition`, whatever key it is added with
        ink.add(roll, forKey: kCATransition)
        return roll
    }
}

/// Resting pointer tracking on iOS/iPadOS so scene, layout, scroll, and Core Animation updates reconcile SVG hover.
struct HoverTrack {
    weak var target: NodeView?
    weak var window: UIWindow?
    var point: CGPoint?
    var reconcileOwed = false
    var scrollReconcileOwed = false
    /// One-shot post-commit FrameClock tick owed after an `.svg`/`.animations` batch attaches
    /// or updates a presented Core Animation whose `presentation()` is stale until `CATransaction` flushes.
    var postCommitOwed = false
    var pendingAnimationNodes: Set<UInt32> = []
    var reconcileDepth = 0
    /// Reusable one-shot timer waiting for a delayed hit-geometry animation to enter its active interval.
    let wakeTimer = WakeTimer()
    /// Stable token registered with `FrameClock.shared` while a hit-geometry animation runs.
    let followToken = NSObject()
}

extension Presenter {
    package func hover(_ view: NodeView, _ over: Bool) {
        if applying { afterBatch { [weak self] in self?.hover(view, over) }; return }
        guard views[view.id] === view else { return }
        if over {
            hoverTrack.target = view
            setSvgHover([], owner: nil, boxes: hoverAncestors(from: view), fallbackHovered: view)
        } else {
            let remaining = hoveredNodes.filter { $0 !== view && !$0.isDescendant(of: view) }
            if let target = hoverTrack.target, target === view || target.isDescendant(of: view) {
                clearHoverTracking()
                hoverTrack.target = remaining.first
            }
            let keepSvgOwner = hoveredSvgOwner.flatMap { views[$0] }.flatMap { !$0.isDescendant(of: view) ? $0 : nil }
            setSvgHover(keepSvgOwner != nil ? hoveredSvg : [], owner: keepSvgOwner, boxes: remaining)
            if hovered === view { hovered = hoveredNodes.first }
        }
    }

    func clearHoverTracking() {
        hoverTrack.target = nil
        hoverTrack.window = nil
        hoverTrack.point = nil
        hoverTrack.reconcileOwed = false
        hoverTrack.scrollReconcileOwed = false
        hoverTrack.postCommitOwed = false
        hoverTrack.pendingAnimationNodes.removeAll(keepingCapacity: true)
        hoverTrack.wakeTimer.cancel()
        FrameClock.shared.drop(hoverTrack.followToken)
    }

    var hoverFollowPending: Bool { FrameClock.shared.wants(hoverTrack.followToken) }
    var hoverWakePending: Bool { hoverTrack.wakeTimer.isPending }
    var hoverWakeTimerIdentity: AnyObject? { hoverTrack.wakeTimer.timerIdentity }
    func fireHoverWake() { hoverTrack.wakeTimer.fireNow() }

    /// Whether `view` and all of its ancestors are visible and none of its clipping ancestors exclude `windowPoint`.
    private static func visibleAndUnclipped(_ view: UIView, at windowPoint: CGPoint) -> Bool {
        var cur: UIView? = view
        while let v = cur {
            if v.isHidden { return false }
            if v !== view, v.clipsToBounds, !v.bounds.contains(v.convert(windowPoint, from: nil)) {
                return false
            }
            cur = v.superview
        }
        return true
    }

    /// Scheduling state for Core Animations in `window` that can change the hover target at `point`.
    private func hoverAnimationWatch(in window: UIWindow, at point: CGPoint) -> HitAnimationWatch {
        let activeUnderPointer = !hoveredNodes.isEmpty || !hoveredSvg.isEmpty || hoveredInline != nil
        var watch: HitAnimationWatch = .idle
        if let svg {
            watch.merge(svg.hitAnimationWatch { id in
                guard let view = views[id],
                      view.window === window, !view.inert, view.isUserInteractionEnabled,
                      Self.visibleAndUnclipped(view, at: point) else { return nil }
                let local = view.local(point)
                if view.clipsToBounds, !view.bounds.contains(local) { return nil }
                let box = view.surface?.frame ?? view.ownBox
                if (local.x < box.minX || local.x >= box.maxX) && (view.style["overflow_x"]?.string ?? "visible") != "visible" { return nil }
                if (local.y < box.minY || local.y >= box.maxY) && (view.style["overflow_y"]?.string ?? "visible") != "visible" { return nil }
                if let clip = view.presentedClipPath, !clip.contains(local, using: view.clipRule) { return nil }
                let affectsSelf = svg.hasHover(id) || pointerNodes(from: view).contains { $0.handlers.contains("hover") }
                guard affectsSelf || activeUnderPointer else { return nil }
                return local
            })
            if watch == .active { return .active }
        }
        for node in pointerNodes(from: hoverTrack.target) {
            watch.merge(node.layer.hitAnimationWatch)
            if watch == .active { return .active }
        }
        return watch
    }

    /// Keep re-hitting the resting pointer during a Core Animation's active interval
    /// (including the settled frame), sleep until a delayed animation starts, and drop
    /// the clock demand when idle.
    func syncHoverAnimationFollow() {
        guard !resetting, let point = hoverTrack.point, let window = hoverTrack.window else {
            hoverTrack.wakeTimer.cancel()
            FrameClock.shared.drop(hoverTrack.followToken)
            return
        }
        if hoverTrack.postCommitOwed {
            hoverTrack.wakeTimer.cancel()
            FrameClock.shared.want(hoverTrack.followToken, .hoverFollow) { [weak self] _ in
                self?.followHoverAnimation()
            }
            return
        }
        switch hoverAnimationWatch(in: window, at: point) {
        case .idle:
            hoverTrack.wakeTimer.cancel()
            FrameClock.shared.drop(hoverTrack.followToken)
        case .active:
            hoverTrack.wakeTimer.cancel()
            FrameClock.shared.want(hoverTrack.followToken, .hoverFollow) { [weak self] _ in
                self?.followHoverAnimation()
            }
        case .wake(let delay):
            FrameClock.shared.drop(hoverTrack.followToken)
            hoverTrack.wakeTimer.schedule(after: delay) { [weak self] in
                self?.followHoverAnimation()
            }
        }
    }

    /// One display-clock hover reconciliation step for an active or newly committed Core Animation.
    func followHoverAnimation() {
        guard !resetting, !applying else { return }
        hoverTrack.postCommitOwed = false
        guard let point = hoverTrack.point, let window = hoverTrack.window else {
            clearHoverTracking()
            return
        }
        let hit = window.bounds.contains(point) ? window.hitTest(point, with: nil) : nil
        hoverAt(hit: hit, windowPoint: point, window: window, preserveTracking: true)
    }

    /// Re-hit-test a resting pointer after an SVG scene, layout, style, or stacking update on iPadOS.
    func scheduleHoverReconcile() {
        guard hoverTrack.point != nil, !hoverTrack.reconcileOwed, hoverTrack.reconcileDepth < 4 else { return }
        hoverTrack.reconcileOwed = true
        afterBatch { [weak self] in self?.reconcileHover() }
    }

    /// Re-hit-test a resting pointer after a native `UIScrollView` content-offset change on iPadOS.
    package func scheduleHoverReconcileAfterScroll() {
        guard !resetting, hoverTrack.point != nil else { return }
        if applying { scheduleHoverReconcile(); return }
        guard !hoverTrack.scrollReconcileOwed else { return }
        hoverTrack.scrollReconcileOwed = true
        DispatchQueue.main.async { [weak self] in
            guard let self else { return }
            self.hoverTrack.scrollReconcileOwed = false
            if self.applying { self.scheduleHoverReconcile(); return }
            self.reconcileHover()
        }
    }

    /// Schedule a post-batch resting-pointer hit test whenever `batch` contains an op
    /// that can change geometry, stacking order, visibility, or pointer eligibility.
    func scheduleHoverReconcile(for batch: Batch) {
        guard hoverTrack.point != nil else { return }
        var affectsHit = false
        for op in batch.ops {
            switch op.op {
            case .svg, .animations:
                hoverTrack.pendingAnimationNodes.insert(op.id)
                affectsHit = true
            case .create, .frame, .content, .children, .roots, .destroy, .present,
                 .style, .props, .rank, .sticky, .fragments, .exit,
                 .paragraph, .flow, .flight, .land, .layoutPromote, .layoutHits, .layoutHitsWithdrawn:
                affectsHit = true
            default:
                break
            }
        }
        if affectsHit { scheduleHoverReconcile() }
    }

    private func hasPresentedAnimationCommit(in ids: Set<UInt32>, window: UIWindow) -> Bool {
        for id in ids {
            guard let view = views[id], view.window === window, !view.isHidden else { continue }
            if view.kind == "svg", svg?.hasPresentedHitAnimation(id) == true { return true }
            if view.layer.hasHitAnimation { return true }
        }
        return false
    }

    private func reconcileHover() {
        hoverTrack.reconcileOwed = false
        let animatedNodes = hoverTrack.pendingAnimationNodes
        hoverTrack.pendingAnimationNodes.removeAll(keepingCapacity: true)
        guard !resetting, !applying, hoverTrack.reconcileDepth < 4,
              let point = hoverTrack.point, let window = hoverTrack.window else { return }
        hoverTrack.reconcileDepth += 1
        defer { hoverTrack.reconcileDepth -= 1 }
        let hit = window.bounds.contains(point) ? window.hitTest(point, with: nil) : nil
        hoverAt(hit: hit, windowPoint: point, window: window, preserveTracking: true)
        if !animatedNodes.isEmpty, hoverTrack.point != nil, let win = hoverTrack.window,
           hasPresentedAnimationCommit(in: animatedNodes, window: win) {
            hoverTrack.postCommitOwed = true
            syncHoverAnimationFollow()
        }
    }

    /// Live, visible, non-inert ancestor nodes from `view` up, innermost first.
    func pointerNodes(from view: UIView?) -> [NodeView] {
        var nodes: [NodeView] = []
        var cur = view
        while let v = cur {
            if let node = v as? NodeView, views[node.id] === node, !node.inert, !node.isHidden {
                nodes.append(node)
            }
            #if os(iOS)
            let parent = pointerParent(of: v)
            #else
            let parent: UIView? = nil
            #endif
            cur = parent ?? v.superview
        }
        return nodes
    }

    /// Hoverable, enabled ancestor nodes from `view` up, innermost first.
    func hoverAncestors(from view: UIView?) -> [NodeView] {
        pointerNodes(from: view).filter { $0.handlers.contains("hover") }
    }

    /// Leave hovered SVG elements and exited boxes before entering `runId` directly via `hoverInline(_:)`.
    /// Returns `true` only if this transition stayed un-superseded through all leave callbacks.
    func leaveHoverForInline(for runId: UInt32) -> Bool {
        if applying { afterBatch { [weak self] in self?.hoverInline(runId) }; return false }
        hoverTransition &+= 1
        let generation = hoverTransition
        let keepBoxes = inlineOwners[runId].flatMap { views[$0.owner] }.map { hoverAncestors(from: $0) } ?? []
        for id in hoveredSvg {
            guard hoveredSvg.contains(id) else { continue }
            hoveredSvg.removeAll { $0 == id }
            if hoveredSvg.isEmpty { hoveredSvgOwner = nil }
            guard !resetting, hoverTransition == generation else { return false }
            onHover?(id, false)
            guard !resetting, hoverTransition == generation else { return false }
        }
        for h in hoveredNodes where !keepBoxes.contains(where: { $0 === h }) {
            guard hoveredNodes.contains(where: { $0 === h }) else { continue }
            hoveredNodes.removeAll { $0 === h }
            hovered = hoveredNodes.first
            send(h.id) { [self] in
                guard hoverTransition == generation else { return }
                onHover?(h.id, false)
            }
            guard !resetting, hoverTransition == generation else { return false }
        }
        hovered = hoveredNodes.first
        return !resetting && hoverTransition == generation
    }

    /// Transition hover across SVG elements, their box ancestors, and inline hover runs (LLP 1055.000 D17):
    /// leaves run innermost first (inline/SVG then exited boxes), enters run outermost first (boxes then SVG/inline).
    func setSvgHover(_ svgPath: [UInt32], owner: NodeView?, boxes: [NodeView], inline: UInt32? = nil, fallbackHovered: NodeView? = nil) {
        if applying {
            afterBatch { [weak self] in self?.setSvgHover(svgPath, owner: owner, boxes: boxes, inline: inline, fallbackHovered: fallbackHovered) }
            return
        }
        hoverTransition &+= 1
        inlineHoverTransition &+= 1
        let generation = hoverTransition
        let nextInline = inline.flatMap { inlineEnabled($0) ? $0 : nil }
        if hoveredInline != nextInline {
            hoverInline(nil)
            guard !resetting, hoverTransition == generation else { return }
        }
        let ownerId = owner?.id
        let keptSvg = hoveredSvgOwner == ownerId ? svgPath : []
        for id in hoveredSvg where !keptSvg.contains(id) {
            guard hoveredSvg.contains(id) else { continue }
            hoveredSvg.removeAll { $0 == id }
            if hoveredSvg.isEmpty { hoveredSvgOwner = nil }
            guard !resetting, hoverTransition == generation else { return }
            onHover?(id, false)
            guard !resetting, hoverTransition == generation else { return }
        }
        func eligible(_ node: NodeView) -> Bool {
            views[node.id] === node && !node.inert && !node.isHidden && node.handlers.contains("hover")
        }
        let nextBoxes = boxes.filter(eligible)
        for node in hoveredNodes where !nextBoxes.contains(where: { $0 === node }) {
            guard hoveredNodes.contains(where: { $0 === node }) else { continue }
            hoveredNodes.removeAll { $0 === node }; hovered = hoveredNodes.first
            send(node.id) { [self] in
                guard hoverTransition == generation else { return }
                onHover?(node.id, false)
            }
            guard !resetting, hoverTransition == generation else { return }
        }
        for node in nextBoxes.reversed() where !hoveredNodes.contains(where: { $0 === node }) {
            guard eligible(node) else { continue }
            hoveredNodes.insert(node, at: 0); hovered = hoveredNodes.first
            send(node.id) { [self] in
                guard hoverTransition == generation, eligible(node) else { return }
                onHover?(node.id, true)
            }
            guard !resetting, hoverTransition == generation else { return }
        }
        hoveredNodes.removeAll { !eligible($0) }
        guard !resetting, hoverTransition == generation else { return }
        hovered = hoveredNodes.first ?? fallbackHovered.flatMap { views[$0.id] === $0 && !$0.inert && !$0.isHidden ? $0 : nil }
        if let owner, let ownerId, !svgPath.isEmpty {
            func svgEligible(_ element: UInt32) -> Bool {
                views[ownerId] === owner && !owner.inert && !owner.isHidden
                    && svg?.containsHover(ownerId, element: element) == true
            }
            for id in svgPath.reversed() where !hoveredSvg.contains(id) {
                guard !resetting, hoverTransition == generation, svgEligible(id) else { continue }
                hoveredSvg.insert(id, at: 0); hoveredSvgOwner = ownerId
                onHover?(id, true)
                guard !resetting, hoverTransition == generation else { return }
            }
            hoveredSvg.removeAll { !svgEligible($0) }
            if hoveredSvg.isEmpty { hoveredSvgOwner = nil }
        }
        if let nextInline, hoveredInline != nextInline, inlineEnabled(nextInline) {
            guard !resetting, hoverTransition == generation else { return }
            hoveredInline = nextInline
            onHover?(nextInline, true)
        }
    }

    private static func hasHoverTracking(in nodes: [NodeView]) -> Bool {
        #if !os(tvOS)
        return nodes.contains { $0.hoverRecognizer != nil }
        #else
        return false
        #endif
    }

    /// Hover at `hit` (`windowPoint` in `window`): dispatches SVG shape hover
    /// paths when landing on an `svg`, inline hover runs when landing on one,
    /// else ordinary box hover. Pointer-driven exits onto untracked views clear
    /// the saved pointer location so stale exit points cannot falsely re-enter
    /// later; layout- and animation-driven reconciliations (`preserveTracking`)
    /// preserve the location while the pointer remains in `window` so restoring
    /// stacking or `pointer-events` re-enters without a pointer move.
    func hoverAt(hit: UIView?, windowPoint: CGPoint, window: UIWindow? = nil, preserveTracking: Bool = false) {
        defer { syncHoverAnimationFollow() }
        let nodes = pointerNodes(from: hit)
        let win = window ?? hit?.window ?? viewport.window
        let tracked = hit != nil && Self.hasHoverTracking(in: nodes)
        if tracked, let win {
            hoverTrack.window = win
            hoverTrack.point = windowPoint
        } else if preserveTracking, let win, !win.isHidden, win.bounds.contains(windowPoint) {
            hoverTrack.window = win
            hoverTrack.point = windowPoint
            hoverTrack.target = nil
        } else {
            clearHoverTracking()
        }
        let boxes = nodes.filter { $0.handlers.contains("hover") }
        if let svgNode = nodes.first, svgNode === hit, svgNode.kind == "svg" {
            if tracked { hoverTrack.target = svgNode }
            let svgPath = svg?.pointerHit(svgNode.id, at: svgNode.local(windowPoint)).hover ?? []
            setSvgHover(svgPath, owner: svgNode, boxes: boxes)
            return
        }
        if let node = nodes.first, node === hit,
           let run = node.inlineTarget(at: node.local(windowPoint), handler: "hover") {
            if tracked { hoverTrack.target = node }
            setSvgHover([], owner: nil, boxes: boxes, inline: run.id)
            return
        }
        if tracked {
            hoverTrack.target = (nodes.first.flatMap { $0 === hit ? $0 : nil }) ?? boxes.first
        }
        setSvgHover([], owner: nil, boxes: boxes)
    }
}

extension NodeView {
    /// Whether an out-of-box `point` hits a painted element of this unclipped SVG scene.
    func svgOverflowHits(_ point: CGPoint) -> Bool {
        guard kind == "svg", hasSvgScene, !inert, !isHidden, isUserInteractionEnabled else { return false }
        if placedAncestor?.placementHidden == true || hidesBack() || presenter?.navigation.searchCovers(self) == true { return false }
        if let clip = presentedClipPath, !clip.contains(point, using: clipRule) { return false }
        let box = surface?.frame ?? ownBox
        let outsideX = point.x < box.minX || point.x >= box.maxX
        let outsideY = point.y < box.minY || point.y >= box.maxY
        if outsideX && (style["overflow_x"]?.string ?? "visible") != "visible" { return false }
        if outsideY && (style["overflow_y"]?.string ?? "visible") != "visible" { return false }
        return presenter?.svg?.hits(id, at: point) == true
    }

    func syncHoverRecognizer() {
        #if !os(tvOS)
        let wants = handlers.contains("hover")
            || inlineText.contains(where: { $0.handlers.contains("hover") })
            || (kind == "svg" && presenter?.svg?.hasHover(id) == true)
        if wants, hoverRecognizer == nil {
            let g = UIHoverGestureRecognizer(target: self, action: #selector(hovering(_:)))
            // Hover observes pointer movement; it must never hold or cancel
            // finger events while a node is removed by a URL replacement.
            g.delaysTouchesBegan = false
            g.delaysTouchesEnded = false
            g.cancelsTouchesInView = false
            addGestureRecognizer(g)
            hoverRecognizer = g
        } else if !wants, let g = hoverRecognizer {
            g.removeTarget(nil, action: nil)
            removeGestureRecognizer(g)
            hoverRecognizer = nil
        }
        #endif
    }
}

#if !os(tvOS)
extension NodeView {
    /// The pointer is over an SVG shape, an inline hover run, or the rest of the view.
    @objc func hovering(_ g: UIHoverGestureRecognizer) {
        guard let presenter else { return }
        let local = g.location(in: self)
        let win = window
        let winPt = win != nil ? convert(local, to: nil) : local
        switch g.state {
        case .ended, .cancelled, .failed:
            // Ignore stale exits once another sibling or descendant has already taken hover.
            let ownsInline = presenter.hoveredInline.flatMap { presenter.inlineOwners[$0]?.owner } == id
            let ownsSvg = kind == "svg" && presenter.hoveredSvgOwner == id
            let ownsBox = presenter.hoverTrack.target === self || presenter.hovered === self
                || presenter.hoveredNodes.contains(where: { $0 === self })
            guard ownsInline || ownsSvg || ownsBox else { return }
            // When the pointer moved onto another view in the window (such as a hoverable
            // parent's padding or a sibling), transition to that hit so shared ancestors
            // stay hovered instead of firing spurious leaves.
            if g.state == .ended, let win, win.bounds.contains(winPt),
               let hit = win.hitTest(winPt, with: nil), !hit.isDescendant(of: self) {
                presenter.hoverAt(hit: hit, windowPoint: winPt, window: win)
                return
            }
            let remaining = presenter.hoveredNodes.filter { anc in
                anc !== self && !anc.isDescendant(of: self)
                    && (anc.hoverRecognizer?.state == .began || anc.hoverRecognizer?.state == .changed)
            }
            presenter.clearHoverTracking()
            presenter.hoverTrack.target = remaining.first
            if ownsInline { presenter.hoverInline(nil) }
            presenter.setSvgHover([], owner: nil, boxes: remaining)
        default:
            if let win {
                let hit = win.hitTest(winPt, with: nil)
                if kind == "svg" {
                    // Respect occluding overlays and `pointer-events: none` fallthrough.
                    presenter.hoverAt(hit: hit, windowPoint: winPt, window: win)
                    return
                }
                if let hit, hit !== self, hit.isDescendant(of: self) {
                    let chain = presenter.pointerNodes(from: hit).prefix(while: { $0 !== self })
                    if let svgNode = chain.first, svgNode === hit, svgNode.kind == "svg" {
                        presenter.hoverAt(hit: svgNode, windowPoint: winPt, window: win)
                        return
                    }
                    if let owner = chain.first(where: { $0.hoverRecognizer != nil }) {
                        presenter.hoverAt(hit: owner, windowPoint: winPt, window: win)
                        return
                    }
                } else if hit !== self {
                    // An occluding sibling or parent took the hit.
                    presenter.hoverAt(hit: hit, windowPoint: winPt, window: win)
                    return
                }
            } else if kind == "svg" {
                presenter.hoverAt(hit: self, windowPoint: winPt, window: nil)
                return
            }
            if let run = inlineTarget(at: local, handler: "hover") {
                if let win {
                    presenter.hoverTrack.window = win
                    presenter.hoverTrack.point = winPt
                }
                presenter.hoverTrack.target = self
                presenter.setSvgHover([], owner: nil, boxes: presenter.hoverAncestors(from: self), inline: run.id)
                presenter.syncHoverAnimationFollow()
                return
            }
            if win == nil, let svgOwnerId = presenter.hoveredSvgOwner,
               let svgOwner = presenter.views[svgOwnerId], svgOwner !== self, svgOwner.isDescendant(of: self) {
                return
            }
            if let win {
                presenter.hoverTrack.window = win
                presenter.hoverTrack.point = winPt
            }
            presenter.hover(self, true)
            presenter.syncHoverAnimationFollow()
        }
    }
}
#endif

/// How an `<edges>` row names an edge (`edgeName`).
enum EdgeName { case logical, physical }
#endif
