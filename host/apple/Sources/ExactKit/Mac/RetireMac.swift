// Destroyed subtrees on AppKit: a batch's many plain ones retire in one
// pass, and the views they held leave the window a few a turn (`Teardown`).
#if os(macOS)
import AppKit
import ExactCore
import QuartzCore

extension Presenter {
    /// Plain destroyed subtrees pulled out of a batch's op loop so
    /// their AppKit removals and cache teardown do not stall a single turn
    /// (for example a keyed virtual list page shift dropping offscreen rows).
    struct DirectRetire {
        static let minimumDestroys = 32
        static let plainKinds: Set<String> = ["view", "text", "image"]
        let ops: [Bool]
        let all: [UInt32]
        let tops: [UInt32]

        /// Collect every destroyed node ID referenced by a non-destroy op, across
        /// typed fields and adapter payloads (`flight.from`, drag targets/clips, etc.).
        static func collectDestroyedReferences(in op: BatchOp, destroyed: Set<UInt32>, into out: inout Set<UInt32>) {
            guard !destroyed.isEmpty else { return }
            func mark(_ id: UInt32?) { if let id, destroyed.contains(id) { out.insert(id) } }
            func markAll(_ ids: [UInt32]?) {
                guard let ids else { return }
                for id in ids where destroyed.contains(id) { out.insert(id) }
            }
            func markBatchValue(_ value: BatchValue) {
                switch value {
                case .number(let n):
                    if n >= 0, let id = UInt32(exactly: n), destroyed.contains(id) { out.insert(id) }
                case .array(let a):
                    for item in a { markBatchValue(item) }
                case .object(let o):
                    for item in o.values { markBatchValue(item) }
                default: break
                }
            }
            func markAny(_ value: Any) {
                if let num = value as? NSNumber {
                    if CFGetTypeID(num) == CFBooleanGetTypeID() { return }
                    let d = num.doubleValue
                    if d >= 0, let id = UInt32(exactly: d), destroyed.contains(id) { out.insert(id) }
                } else if let dict = value as? [String: Any] {
                    for item in dict.values { markAny(item) }
                } else if let arr = value as? [Any] {
                    for item in arr { markAny(item) }
                }
            }
            mark(op.nodeID)
            markAll(op.ids)
            markAll(op.withdrawnIDs)
            mark(op.layoutParent)
            markAll(op.layoutKeep)
            if let boxes = op.layoutBoxes {
                for box in boxes { mark(box.id); mark(box.before); mark(box.end) }
            }
            if let children = op.layoutChildren {
                for child in children { mark(child.id) }
            }
            if let collections = op.collections {
                for c in collections {
                    mark(c.view); mark(c.parent)
                    for row in c.rows { mark(row.view); mark(row.root) }
                    for fixed in c.fixed { mark(fixed.view); markAll(fixed.roots) }
                }
            }
            if let tables = op.sectionTables {
                for value in tables { markBatchValue(value) }
            }
            if !op.payload.isEmpty { markAny(op.payload) }
        }
    }

    /// Classifies plain destroyed subtrees in a batch with many
    /// `destroy` ops. Any subtree holding a non-plain or cross-referenced node
    /// stays on `destroyOne`.
    func prepareDirectRetire(_ batch: Batch) -> DirectRetire? {
        let ops = batch.ops
        guard ops.count >= DirectRetire.minimumDestroys else { return nil }
        var destroyed = Set<UInt32>()
        for op in ops where op.op == .destroy { destroyed.insert(op.id) }
        guard destroyed.count >= DirectRetire.minimumDestroys else { return nil }
        var touched = Set<UInt32>()
        for op in ops where op.op != .destroy {
            if op.op == .create { touched.insert(op.id) }
            DirectRetire.collectDestroyedReferences(in: op, destroyed: destroyed, into: &touched)
        }
        if let reads = batch.controlReads {
            for id in reads.keys where destroyed.contains(id) { touched.insert(id) }
        }
        if let inspectors = batch.routeInspectors {
            for item in inspectors {
                if destroyed.contains(item.route) { touched.insert(item.route) }
                if destroyed.contains(item.view) { touched.insert(item.view) }
            }
        }
        func isPlain(_ id: UInt32, _ v: NodeView) -> Bool {
            guard !touched.contains(id), v.superview != nil, DirectRetire.plainKinds.contains(v.kind) else { return false }
            guard v.scroll == nil, !scrollers.contains(id), listViews[id] == nil, leaving[id] == nil,
                  !navigation.keepsForExit(id), !navigation.tracks(id), v.props["hatch"] == nil,
                  controls.controls[id] == nil else { return false }
            guard subsystemTracked.isEmpty || !subsystemTracked.contains(id) else { return false }
            guard !boxAnimations.tracks(id), !blocks.hasEntry(id), !fixedOverlay.isLifted(v), !fixedOverlay.ownsHolder(for: v), tableGrid.sizes[id] == nil,
                  tableGrid.places[id] == nil, !toolbar.reads.nodes.contains(id) else { return false }
            return !v.hasBoxFilter && v.field == nil && v.textArea == nil && v.video == nil
                && v.web == nil && v.metal == nil && v.overlay == nil && v.glassFollower == nil
        }
        var topOf: [UInt32: UInt32] = [:]
        var unsafeTops = Set<UInt32>()
        func outermost(of node: NodeView) -> UInt32 {
            if let known = topOf[node.id] { return known }
            var chain: [UInt32] = [node.id]
            var cur = node
            while let up = cur.nodeSuperview, destroyed.contains(up.id) {
                if let known = topOf[up.id] {
                    for id in chain { topOf[id] = known }
                    return known
                }
                cur = up
                chain.append(cur.id)
            }
            for id in chain { topOf[id] = cur.id }
            return cur.id
        }
        for op in ops where op.op == .destroy {
            guard let v = views[op.id] else { continue }
            let top = outermost(of: v)
            if !isPlain(op.id, v) { unsafeTops.insert(top) }
        }
        var skip = [Bool](repeating: false, count: ops.count)
        var all: [UInt32] = [], tops: [UInt32] = [], seenTops = Set<UInt32>(), seen = Set<UInt32>()
        all.reserveCapacity(destroyed.count)
        for (index, op) in ops.enumerated() where op.op == .destroy {
            let id = op.id
            guard let v = views[id], let top = topOf[id], !unsafeTops.contains(top),
                  seen.insert(id).inserted else { continue }
            skip[index] = true
            all.append(id)
            if id == top, seenTops.insert(top).inserted { tops.append(top) }
        }
        guard all.count >= DirectRetire.minimumDestroys else { return nil }
        return DirectRetire(ops: skip, all: all, tops: tops)
    }

    /// Retires the plain subtrees collected by `prepareDirectRetire` before the
    /// batch's op loop. On interactive turns, outermost tops stay offstage for
    /// incremental `Teardown`; tops inside a `TableRowCell` detach once at the
    /// top and defer descendant `forget()`. Under a frozen clock, each top
    /// detaches once (skipping redundant descendant `removeFromSuperview()`).
    func applyDirectRetire(_ plan: DirectRetire, retiring: inout Set<UInt32>) {
        let ids = Set(plan.all)
        if let sw = mouseSwipe.candidate?.id, ids.contains(sw) { mouseSwipe.retire(sw) }
        if let lp = mouseLayoutPan.candidate?.id, ids.contains(lp) { mouseLayoutPan.retire(lp) }
        if let hd = mouseDrags.height.armed?.id, ids.contains(hd) { mouseDrags.height.retire(hd) }
        if let td = mouseDrags.transform.armed?.id, ids.contains(td) { mouseDrags.transform.retire(td) }
        if let rm = reorders.mouse.armed?.id, ids.contains(rm) { reorders.mouse.retire(rm) }
        focusEvents.removed(all: ids)
        if let ph = pointerHeld, ids.contains(ph) { pointerHeld = nil }
        if !pointerPath.isEmpty { pointerPath.removeAll { ids.contains($0) } }
        MainActor.assumeIsolated { if let held = HeldState.view, held.presenter === self, ids.contains(held.id) { held.holdGone() } }
        let bubbled = mouseChain.bubbledPress
        let hasReader = session?.text.readerParagraphs.isEmpty == false
        let hasAutofocus = !autofocusProcessed.isEmpty
        let hasPendingScrolls = !pendingScrolls.isEmpty
        let hasListTravel = !listTravel.isEmpty
        let hasListFill = !listFillCosts.isEmpty
        let hasTextOwed = !textWorkOwed.isEmpty
        let deferTeardown = !ExactEnv.agentFreezes && session?.clock == nil
        let rasters = session?.rasters
        var removed: [UInt32: NodeView] = [:]
        removed.reserveCapacity(plan.all.count)
        retiring.reserveCapacity(retiring.count + plan.all.count)
        for id in plan.all {
            chrome.unplace(id)
            guard let gone = views.removeValue(forKey: id) else { continue }
            if let bubbled { bubbled.cancel(in: gone) }
            if hasReader { session?.text.readerParagraphs.removeValue(forKey: id) }
            if hasAutofocus { autofocusProcessed.remove(ObjectIdentifier(gone)) }
            if hasPendingScrolls { pendingScrolls.remove(id) }
            if hasListTravel { listTravel.removeValue(forKey: id) }
            if hasListFill { listFillCosts.removeValue(forKey: id) }
            if hasTextOwed { textWorkOwed.remove(id) }
            if gone.kind == "image" { rasters?.cancel(id) }
            gone.held = true
            if gone.hasToolTip { gone.setToolTip(nil) }
            if gone.hasCursorRects { gone.window?.invalidateCursorRects(for: gone) }
            removed[id] = gone
            retiring.insert(id)
        }
        if deferTeardown {
            var detachedTops = Set<UInt32>()
            for topID in plan.tops {
                guard let top = removed[topID] else { continue }
                if let window = top.window, let responder = window.firstResponder as? NSView,
                   responder.isDescendant(of: top), !window.makeFirstResponder(nil) {
                    window.endEditing(for: nil)
                }
                if tables.holdsRow(topID) {
                    detachedTops.insert(topID)
                    top.removeFromSuperview()
                    teardown.forgetAsRemoved(top)
                } else {
                    top.needsTeardownForget = true
                    top.holdOffstage()
                    teardown.add(top)
                }
            }
            for id in plan.all {
                guard let gone = removed[id] else { continue }
                if gone.needsTeardownForget { continue }
                if detachedTops.isEmpty {
                    gone.needsTeardownForget = true
                } else {
                    var up = gone.nodeSuperview
                    var inDetached = detachedTops.contains(id)
                    while !inDetached, let parent = up {
                        if detachedTops.contains(parent.id) { inDetached = true; break }
                        up = parent.nodeSuperview
                    }
                    if inDetached {
                        if !detachedTops.contains(id) { teardown.forgetAsRemoved(gone) }
                    } else {
                        gone.needsTeardownForget = true
                    }
                }
            }
        } else {
            for topID in plan.tops { removed[topID]?.removeFromSuperview() }
            for id in plan.all { removed[id]?.forget() }
        }
    }

    func destroyOne(_ id: UInt32, retired: inout Set<UInt32>) {
        chrome.unplace(id)
        elements.destroyed(id)
        blocks.destroyed(id)
        stickies.forget(id); fixedOverlay.forget(id, owner: views[id] ?? leaving[id]?.view, members: leaving[id]?.members ?? [])
        tableGrid.forget(id)
        flightHost.forget(id)
        views[id]?.holdGone()
        if endExit(id) { return }
        // A route that left with its exit to play stays for it (RouteTransitionMac.swift).
        if navigation.keepsForExit(id) { beginExit(id); return }
        // A box under one this batch released leaves the window with it.
        let parentAlreadyRetired = views[id]?.nodeSuperview.map { retired.contains($0.id) } == true
        if let gone = release(id, forget: true, retiring: &retired), !parentAlreadyRetired { gone.removeFromSuperview() }
    }

    /// Removes now the views a batch took down: before a carrier's request
    /// reads a live run, or a reset replaces the tree.
    func finishTeardown() { teardown.finish() }
}

/// Views a batch took out, removed a few each turn, innermost first so
/// that each removal is one view's.
final class Teardown {
    private struct Branch {
        let node: NodeView
        var children: [NodeView]
        init(_ node: NodeView) {
            self.node = node
            children = node.structuralChildren
        }
    }
    private var roots: [NodeView?] = []
    private var next = 0
    private var path: [Branch] = []
    private var tops = Set<ObjectIdentifier>()
    /// Released boxes whose caches go as each is removed.
    private var forgetting: [ObjectIdentifier: NodeView] = [:]
    private var scheduled = false
    private static let turnSeconds = 0.0015

    func add(_ top: NodeView) {
        roots.append(top)
        tops.insert(ObjectIdentifier(top))
        schedule()
    }

    /// Takes every waiting view down now: the presenter's tree is being replaced, or an agent reads the window.
    func finish() {
        while hasWork { advance() }
    }

    func forgetAsRemoved(_ node: NodeView) {
        forgetting[ObjectIdentifier(node)] = node
        schedule()
    }

    /// Whether `view` is a top that waits here to be removed.
    func holds(_ view: NSView) -> Bool { !tops.isEmpty && tops.contains(ObjectIdentifier(view)) }
    func holds(_ identity: ObjectIdentifier) -> Bool { !tops.isEmpty && tops.contains(identity) }

    private var hasWork: Bool { !path.isEmpty || next < roots.count || !forgetting.isEmpty }

    private func schedule() {
        guard !scheduled, hasWork else { return }
        scheduled = true
        DispatchQueue.main.async { [weak self] in self?.step() }
    }

    private func step() {
        scheduled = false
        let deadline = CACurrentMediaTime() + Self.turnSeconds
        while hasWork, CACurrentMediaTime() < deadline { advance() }
        schedule()
    }

    /// Discover one child or remove one leaf. Walking the whole outgoing tree in
    /// the batch's turn would still hold the display link, even if the removals happened later.
    private func advance() {
        if path.isEmpty {
            guard next < roots.count, let top = roots[next] else {
                // A box whose top was removed at once rather than here.
                forgetting.popFirst()?.value.forget()
                return
            }
            roots[next] = nil
            next += 1
            if next == roots.count { roots = []; next = 0 }
            path.append(Branch(top))
        }
        let last = path.count - 1
        if let child = path[last].children.popLast() {
            // A child may have joined the new tree since this branch was opened.
            if child.held, child.nodeSuperview === path[last].node {
                path.append(Branch(child))
            }
            return
        }
        let node = path.removeLast().node
        let parent = path.last?.node
        if node.needsTeardownForget { node.needsTeardownForget = false; node.forget() }
        else { forgetting.removeValue(forKey: ObjectIdentifier(node))?.forget() }
        if parent == nil || node.nodeSuperview === parent { node.removeFromSuperview() }
        tops.remove(ObjectIdentifier(node))
    }
}

extension NodeView {
    /// Drawn but unseen, unhit and off the accessibility tree while
    /// `Teardown` takes it down; what is written to `alphaValue` meanwhile is
    /// kept. The box stays where it stands: moving a 2,400-view subtree to
    /// another superview in the same window costs AppKit about 15 ms and
    /// draws all of it again.
    func holdOffstage() {
        guard offstageAlpha == nil else { return }
        let alpha = alphaValue
        super.alphaValue = 0
        offstageAlpha = alpha
    }

    /// About to be added to `parent`'s container: the parent it mounts under
    /// (`inKeptRow`), and a paragraph's layer state.
    func prepareToMount(under parent: NodeView? = nil) {
        mountParent = parent
        if presenter?.hasRenewedLists == true { NodeView.mountEpoch &+= 1 }
        guard kind == "text" else { return }
        wantsLayer = true
        applyShadow()
        if let hide = boxFilter?.hide { layer?.mask = hide } else { applyBoxMask() }
        setPaintPosition(paintZPosition)
        applyTransform()
    }
}
#endif
