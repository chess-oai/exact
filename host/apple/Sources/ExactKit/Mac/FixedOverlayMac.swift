// LLP 1083.001 D4: `position: fixed` on AppKit. Fixed views mount in a pass-through
// flipped holder pinned to their containing block (the viewport, a host-given block, or
// a CSS fixed containing block ancestor), ordered by CSS paint rank while bubbling
// events to their authored parent. A host-given block's holder ranks one below its lowest
// mounted box when all are direct children with rank > 1; others stay at depth 0 (empty destroy keeps rank).
#if os(macOS)
import AppKit
import ExactCore

/// Pass-through overlay view holding `position: fixed` views for one containing block.
package final class FixedHolder: NSView {
    final class Entry {
        weak var view: NodeView?
        let order: UInt64
        var exiting = false
        init(_ view: NodeView, order: UInt64) { (self.view, self.order) = (view, order) }
    }
    var entries: [Entry] = []
    var onChildrenChanged: (() -> Void)?
    var clearWhenEmpty = false
    /// The mounted fixed boxes currently hosted directly inside this holder.
    var mountedViews: [NodeView] { entries.compactMap(\.view).filter { $0.superview === self } }

    package override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
        clipsToBounds = true
    }

    @available(*, unavailable)
    package required init?(coder: NSCoder) { fatalError("init(coder:) is not used") }

    package override var isFlipped: Bool { true }
    package override func isAccessibilityElement() -> Bool { false }

    package override func hitTest(_ point: NSPoint) -> NSView? {
        guard !isHidden, frame.contains(point) else { return nil }
        let inside = convert(point, from: superview)
        for view in NodeView.hitOrder(subviews) {
            if let hit = view.hitTest(inside) { return hit }
        }
        return nil
    }
}

package final class FixedOverlay {
    private final class WeakNode {
        weak var view: NodeView?
        init(_ view: NodeView) { self.view = view }
    }

    nonisolated(unsafe) private static let states = NSMapTable<Presenter, FixedOverlay>(keyOptions: [.weakMemory, .objectPointerPersonality], valueOptions: .strongMemory)

    package static func of(_ presenter: Presenter) -> FixedOverlay {
        if let existing = states.object(forKey: presenter) { return existing }
        let made = FixedOverlay()
        states.setObject(made, forKey: presenter)
        return made
    }

    package let viewportHolder = FixedHolder(frame: .zero)
    private var blockHolders: [ObjectIdentifier: FixedHolder] = [:]
    private var cbHolders: [ObjectIdentifier: FixedHolder] = [:]
    private var holderOwners: [ObjectIdentifier: WeakNode] = [:]
    private var authoredParents: [UInt32: WeakNode] = [:]
    private var mountedIn: [UInt32: FixedHolder] = [:]
    private var pending: Set<UInt32> = []
    private var seq: UInt64 = 0
    private weak var presenter: Presenter?
    var rankCount = 0

    package func authoredParent(of node: NodeView) -> NodeView? {
        guard mountedIn[node.id] != nil else { return nil }
        return authoredParents[node.id]?.view
    }

    package func isLifted(_ view: NodeView) -> Bool { mountedIn[view.id] != nil }

    package func isViewportSibling(of view: NSView) -> Bool {
        viewportHolder.superview != nil && viewportHolder.superview === view.superview
    }

    package func modalRoot(for viewport: NSView) -> NSView? {
        isViewportSibling(of: viewport) ? viewport.superview : viewport
    }
    package func ownsHolder(for view: NodeView) -> Bool {
        let key = ObjectIdentifier(view)
        if let h = blockHolders[key], holderOwners[ObjectIdentifier(h)]?.view === view { return true }
        if let h = cbHolders[key], holderOwners[ObjectIdentifier(h)]?.view === view { return true }
        return false
    }
    func owner(of holder: FixedHolder) -> NodeView? { holderOwners[ObjectIdentifier(holder)]?.view }
    var liftedIDs: Dictionary<UInt32, FixedHolder>.Keys { mountedIn.keys }

    package func gridOrigin(above holder: NSView) -> GridOrigin? {
        if holder === viewportHolder { return .zero }
        guard let owner = holderOwners[ObjectIdentifier(holder)]?.view else { return nil }
        return owner.grid?.origin ?? .zero
    }

    package func covers(_ clip: NSView, via holder: FixedHolder) -> Bool {
        if holder === viewportHolder { return true }
        guard let owner = holderOwners[ObjectIdentifier(holder)]?.view, clip.isDescendant(of: owner), let parent = holder.superview else { return false }
        guard let branch = sequence(first: clip, next: \.superview).first(where: { $0.superview === parent }), branch !== holder else { return true }
        let hz = holder.layer?.zPosition ?? 0, bz = branch.layer?.zPosition ?? 0
        return hz != bz ? hz > bz : (parent.subviews.firstIndex(of: holder) ?? 0) > (parent.subviews.firstIndex(of: branch) ?? 0)
    }

    /// Whether `view` is a holder this overlay mounted: the viewport's under no node, or a
    /// containing block's under its node `owner`.
    package func inspectionOwns(_ view: NSView, under owner: NodeView?) -> Bool {
        guard let owner else { return view === viewportHolder }
        return holderOwners[ObjectIdentifier(view)]?.view === owner
    }

    func noteHost(_ id: UInt32) { pending.insert(id) }
    func noteRank(_ id: UInt32) { if mountedIn[id] != nil { pending.insert(id) } }

    /// Records authored parents for fixed children and keeps them out of `parent.container`.
    func place(_ parent: NodeView, _ ids: [UInt32], in presenter: Presenter) -> [UInt32] {
        var kept: [UInt32]?
        for (i, id) in ids.enumerated() {
            guard let view = presenter.views[id], view.props["fixedHost"] != nil else {
                kept?.append(id)
                continue
            }
            if kept == nil { kept = Array(ids[..<i]) }
            authoredParents[id] = WeakNode(parent)
            pending.insert(id)
        }
        return kept ?? ids
    }

    /// Mounts, moves, reorders, or restores any fixed view whose `fixedHost` or rank changed.
    func sync(in presenter: Presenter) {
        guard !pending.isEmpty else { return }
        self.presenter = presenter
        let ids = Array(pending)
        pending.removeAll(keepingCapacity: true)
        var dirtyHolders: [ObjectIdentifier: FixedHolder] = [:]
        var leavingIDs: Set<UInt32>?, exitedIDs: Set<UInt32> = [], exitedHolders: [ObjectIdentifier: FixedHolder] = [:]
        for id in ids {
            guard let view = presenter.views[id] else {
                let holder = presenter.leaving.isEmpty ? nil : mountedIn[id]
                if holder != nil, leavingIDs == nil { leavingIDs = Set(presenter.leaving.values.flatMap(\.members).map(\.id)) }
                if let holder, leavingIDs?.contains(id) == true {
                    exitedIDs.insert(id)
                    exitedHolders[ObjectIdentifier(holder)] = holder
                } else { forget(id, destroyed: false) }
                continue
            }
            guard let host = view.props["fixedHost"] else {
                restore(view, in: presenter, dirty: &dirtyHolders)
                continue
            }
            guard let (target, parentID) = resolve(host, in: presenter) else { continue }
            if let parent = presenter.views[parentID] { authoredParents[id] = WeakNode(parent) }
            if let old = mountedIn[id], old !== target {
                remove(view, from: old)
                dirtyHolders[ObjectIdentifier(old)] = old
            }
            mountedIn[id] = target
            if !target.entries.contains(where: { $0.view === view }) {
                seq &+= 1
                target.entries.append(FixedHolder.Entry(view, order: seq))
            }
            dirtyHolders[ObjectIdentifier(target)] = target
            presenter.regrid(view)
        }
        for holder in exitedHolders.values {
            for entry in holder.entries where entry.view.map({ exitedIDs.contains($0.id) }) == true { entry.exiting = true }
            PaintOrder.changed(holder)
        }
        for holder in dirtyHolders.values { reorder(holder) }
    }

    /// Keeps any block/CB holder attached to `parent` sized and raised above its scroll view.
    package func raise(in parent: NodeView) {
        if let holder = liveHolder(in: &blockHolders, for: parent) {
            let frame = parent.laidOutBox
            if holder.frame != frame { holder.frame = frame }
            if parent.subviews.last !== holder { parent.addSubview(holder, positioned: .above, relativeTo: nil) }
        }
        if let holder = liveHolder(in: &cbHolders, for: parent) {
            let container = parent.container
            let frame = parent.scroll == nil ? parent.laidOutBox : CGRect(origin: .zero, size: container.bounds.size)
            if holder.frame != frame { holder.frame = frame }
            if container.subviews.last !== holder { container.addSubview(holder, positioned: .above, relativeTo: nil) }
        }
    }

    func forget(_ id: UInt32, owner: NodeView? = nil, members: [NodeView] = [], destroyed: Bool = true) {
        var removed: Set<UInt32> = [], detach: [NSView] = [], affected: [ObjectIdentifier: FixedHolder] = [:]
        func drop(_ target: UInt32, _ view: NodeView?) {
            pending.remove(target)
            authoredParents.removeValue(forKey: target)
            guard let holder = mountedIn.removeValue(forKey: target) ?? (view?.superview as? FixedHolder) else { return }
            removed.insert(target)
            affected[ObjectIdentifier(holder)] = holder
            if let view, view.superview === holder { detach.append(view) }
        }
        drop(id, nil)
        let exiting = destroyed ? (members.isEmpty ? (presenter?.leaving[id]?.members ?? []) : members) : []
        for member in exiting where member.id != id { drop(member.id, member) }
        if destroyed {
            if let owner { dropHolders(for: owner) }
            for member in exiting { dropHolders(for: member) }
        }
        guard !affected.isEmpty else { return }
        for holder in affected.values { holder.entries.removeAll { $0.view.map { removed.contains($0.id) } ?? true } }
        PaintOrder.begin()
        detach.forEach { $0.removeFromSuperview() }
        affected.values.forEach { PaintOrder.changed($0) }
        PaintOrder.end()
    }

    private func dropHolders(for owner: NodeView) {
        let key = ObjectIdentifier(owner)
        if let holder = blockHolders.removeValue(forKey: key) {
            holder.onChildrenChanged = nil
            holderOwners.removeValue(forKey: ObjectIdentifier(holder))
        }
        if let holder = cbHolders.removeValue(forKey: key) {
            holderOwners.removeValue(forKey: ObjectIdentifier(holder))
        }
    }

    private func liveHolder(in map: inout [ObjectIdentifier: FixedHolder], for owner: NodeView) -> FixedHolder? {
        let key = ObjectIdentifier(owner)
        guard let holder = map[key] else { return nil }
        if holderOwners[ObjectIdentifier(holder)]?.view === owner { return holder }
        map.removeValue(forKey: key)
        holder.onChildrenChanged = nil
        holderOwners.removeValue(forKey: ObjectIdentifier(holder))
        return nil
    }

    func reset() {
        presenter = nil
        pending.removeAll()
        authoredParents.removeAll()
        mountedIn.removeAll()
        viewportHolder.subviews.forEach { $0.removeFromSuperview() }
        viewportHolder.entries.removeAll()
        for holder in blockHolders.values {
            holder.onChildrenChanged = nil
            holder.removeFromSuperview()
        }
        for holder in cbHolders.values { holder.removeFromSuperview() }
        blockHolders.removeAll()
        cbHolders.removeAll()
        holderOwners.removeAll()
    }

    private func resolve(_ spec: String, in presenter: Presenter) -> (FixedHolder, UInt32)? {
        let parts = spec.split(separator: ":")
        if parts.count == 2, parts[0] == "viewport", let parent = UInt32(parts[1]) {
            return (viewportHolder, parent)
        }
        if parts.count == 3, parts[0] == "block", let id = UInt32(parts[1]), let parent = UInt32(parts[2]), let owner = presenter.views[id] {
            let key = ObjectIdentifier(owner)
            if let existing = liveHolder(in: &blockHolders, for: owner) { raise(in: owner); return (existing, parent) }
            let made = FixedHolder(frame: owner.laidOutBox)
            made.onChildrenChanged = { [weak self, weak made] in if let made { self?.rank(made) } }
            owner.addSubview(made)
            blockHolders[key] = made
            holderOwners[ObjectIdentifier(made)] = WeakNode(owner)
            raise(in: owner)
            return (made, parent)
        }
        if parts.count == 3, parts[0] == "cb", let id = UInt32(parts[1]), let parent = UInt32(parts[2]), let owner = presenter.views[id] {
            let key = ObjectIdentifier(owner)
            if let existing = liveHolder(in: &cbHolders, for: owner) { raise(in: owner); return (existing, parent) }
            let container = owner.container
            let made = FixedHolder(frame: owner.scroll == nil ? owner.laidOutBox : CGRect(origin: .zero, size: container.bounds.size))
            made.clipsToBounds = false
            container.addSubview(made)
            cbHolders[key] = made
            holderOwners[ObjectIdentifier(made)] = WeakNode(owner)
            raise(in: owner)
            return (made, parent)
        }
        return nil
    }

    private func restore(_ view: NodeView, in presenter: Presenter, dirty: inout [ObjectIdentifier: FixedHolder]) {
        guard let old = mountedIn.removeValue(forKey: view.id) else { return }
        remove(view, from: old)
        dirty[ObjectIdentifier(old)] = old
        guard let parent = authoredParents.removeValue(forKey: view.id)?.view,
              presenter.views[parent.id] === parent, view.superview !== parent.container else { return }
        if let holder = liveHolder(in: &blockHolders, for: parent), holder.paintPlane != nil, holder.superview === parent.container {
            parent.container.addSubview(view, positioned: .below, relativeTo: holder)
        } else { parent.container.addSubview(view) }
        presenter.regrid(view)
    }

    private func remove(_ view: NodeView, from holder: FixedHolder) {
        holder.entries.removeAll { $0.view == nil || $0.view === view }
        if view.superview === holder { view.removeFromSuperview() }
    }

    private func reorder(_ holder: FixedHolder) {
        holder.entries.removeAll { $0.view == nil }
        holder.entries.sort { a, b in
            let ra = a.view?.rank ?? 0, rb = b.view?.rank ?? 0
            return ra != rb ? ra < rb : a.order < b.order
        }
        var last: NSView?
        for entry in holder.entries where !entry.exiting {
            guard let view = entry.view else { continue }
            if view.superview !== holder {
                holder.addSubview(view, positioned: last == nil ? .below : .above, relativeTo: last)
            } else if let last {
                let li = holder.subviews.firstIndex(of: last) ?? -1
                let vi = holder.subviews.firstIndex(of: view) ?? -1
                if vi != li + 1 { holder.addSubview(view, positioned: .above, relativeTo: last) }
            } else if holder.subviews.first !== view {
                holder.addSubview(view, positioned: .below, relativeTo: nil)
            }
            last = view
        }
        holder.clearWhenEmpty = true
        PaintOrder.changed(holder)
    }

    private func rank(_ holder: FixedHolder) {
        defer { holder.clearWhenEmpty = false }
        guard let owner = holderOwners[ObjectIdentifier(holder)]?.view, owner.presenter?.views[owner.id] === owner,
              blockHolders[ObjectIdentifier(owner)] === holder, holder.superview === owner else { return }
        rankCount += 1
        let mounted = holder.entries.lazy.compactMap(\.view).filter { $0.superview === holder && self.mountedIn[$0.id] === holder }
        if !holder.clearWhenEmpty, !mounted.contains(where: { _ in true }) { return }
        let plane = mounted.allSatisfy({ authoredParents[$0.id]?.view === owner && $0.rank > 1 }) ? mounted.map(\.rank).min().map { $0 - 1 } : nil
        assert(plane.map { $0 >= 1 } ?? true)
        guard holder.paintPlane != plane else { return }
        if plane != nil, owner.subviews.last !== holder { owner.addSubview(holder, positioned: .above, relativeTo: nil) }
        holder.setPaintPlane(plane)
    }
}

extension Presenter {
    package var fixedOverlay: FixedOverlay { FixedOverlay.of(self) }
}
#endif
