// LLP 1083.001 D4: `position: fixed` on UIKit. Fixed views mount in a pass-through
// holder pinned to their containing block (the viewport, a host-given block, or a CSS
// fixed containing block ancestor), ordered by CSS paint rank while bubbling events to
// their authored parent. A host-given block's holder ranks one below its lowest mounted
// box when all are direct children with rank > 1; others stay at depth 0 (empty destroy keeps rank).
#if os(iOS) || os(tvOS)
import UIKit

/// Pass-through overlay view holding `position: fixed` views for one containing block.
package final class FixedHolder: UIView {
    final class Entry {
        weak var view: NodeView?
        let order: UInt64
        var exiting = false
        init(_ view: NodeView, order: UInt64) { (self.view, self.order) = (view, order) }
    }
    var entries: [Entry] = []
    /// The mounted fixed boxes currently hosted directly inside this holder (excluding any lifted into flight).
    var mountedViews: [NodeView] { entries.compactMap(\.view).filter { $0.superview === self } }
    var onChildrenChanged: (() -> Void)?
    var clearWhenEmpty = false

    package override init(frame: CGRect) {
        super.init(frame: frame)
        clipsToBounds = true
        autoresizingMask = [.flexibleWidth, .flexibleHeight]
    }

    @available(*, unavailable)
    package required init?(coder: NSCoder) { fatalError("init(coder:) is not used") }

    #if os(tvOS)
    @available(tvOS 18.0, *)
    package override var isTransparentFocusItem: Bool { true }
    #endif

    package override func hitTest(_ point: CGPoint, with event: UIEvent?) -> UIView? {
        guard !isHidden, isUserInteractionEnabled, self.point(inside: point, with: event) else { return nil }
        return NodeView.hitChildren(in: self, at: point, with: event)
    }
}

package final class FixedOverlay {
    private final class WeakNode {
        weak var view: NodeView?
        init(_ view: NodeView) { self.view = view }
    }

    package let viewportHolder = FixedHolder(frame: .zero)
    private var blockHolders: [ObjectIdentifier: FixedHolder] = [:]
    private var cbHolders: [ObjectIdentifier: FixedHolder] = [:]
    private var holderOwners: [ObjectIdentifier: WeakNode] = [:]
    private var authoredParents: [UInt32: WeakNode] = [:]
    private var mountedIn: [UInt32: FixedHolder] = [:]
    private var pending: Set<UInt32> = []
    private var seq: UInt64 = 0
    private var viewportHolderMountedByOverlay = false
    private weak var presenter: Presenter?
    var rankCount = 0

    package func authoredParent(of node: NodeView) -> NodeView? {
        guard mountedIn[node.id] != nil else { return nil }
        return authoredParents[node.id]?.view
    }

    package func isLifted(_ view: NodeView) -> Bool { mountedIn[view.id] != nil }

    package func isViewportSibling(of view: UIView) -> Bool {
        viewportHolder.superview != nil && viewportHolder.superview === view.superview
    }

    package func ownsHolder(for view: NodeView) -> Bool {
        let key = ObjectIdentifier(view)
        if let h = blockHolders[key], holderOwners[ObjectIdentifier(h)]?.view === view { return true }
        if let h = cbHolders[key], holderOwners[ObjectIdentifier(h)]?.view === view { return true }
        return false
    }

    func owner(of holder: FixedHolder) -> NodeView? { holderOwners[ObjectIdentifier(holder)]?.view }

    package func gridOrigin(above holder: UIView) -> GridOrigin? {
        if holder === viewportHolder { return .zero }
        guard let owner = holderOwners[ObjectIdentifier(holder)]?.view else { return nil }
        return owner.grid?.origin ?? .zero
    }

    package func covers(_ scroller: UIView, via holder: FixedHolder) -> Bool {
        if holder === viewportHolder { return true }
        guard let owner = holderOwners[ObjectIdentifier(holder)]?.view, scroller.isDescendant(of: owner), let parent = holder.superview else { return false }
        guard let branch = sequence(first: scroller, next: \.superview).first(where: { $0.superview === parent }), branch !== holder else { return true }
        return holder.layer.zPosition != branch.layer.zPosition ? holder.layer.zPosition > branch.layer.zPosition : (parent.subviews.firstIndex(of: holder) ?? 0) > (parent.subviews.firstIndex(of: branch) ?? 0)
    }

    /// Whether `view` is a holder this overlay mounted: the viewport's under no node, or a
    /// containing block's under its node `owner`.
    package func inspectionOwns(_ view: UIView, under owner: NodeView?) -> Bool {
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
        if pending.isEmpty {
            if viewportHolderMountedByOverlay, viewportHolder.subviews.isEmpty, viewportHolder.entries.isEmpty {
                viewportHolder.removeFromSuperview()
                viewportHolderMountedByOverlay = false
            }
            return
        }
        self.presenter = presenter
        let ids = Array(pending)
        pending.removeAll(keepingCapacity: true)
        var dirtyHolders: [ObjectIdentifier: FixedHolder] = [:]
        var regridFlying = false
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
                remove(view, from: old, in: presenter)
                dirtyHolders[ObjectIdentifier(old)] = old
            }
            mountedIn[id] = target
            if !target.entries.contains(where: { $0.view === view }) {
                seq &+= 1
                target.entries.append(FixedHolder.Entry(view, order: seq))
            }
            dirtyHolders[ObjectIdentifier(target)] = target
            if presenter.flightHost.slot(of: view) != nil { regridFlying = true } else { presenter.regrid(view) }
        }
        for holder in exitedHolders.values {
            for entry in holder.entries where entry.view.map({ exitedIDs.contains($0.id) }) == true { entry.exiting = true }
            PaintOrder.changed(holder)
        }
        for holder in dirtyHolders.values { reorder(holder, in: presenter) }
        if dirtyHolders[ObjectIdentifier(viewportHolder)] != nil || viewportHolderMountedByOverlay {
            syncViewportHolderMount(in: presenter)
        }
        if regridFlying { presenter.flightHost.regridSlots() }
    }

    /// Keeps any block/CB holder attached to `parent` sized and raised above its scroll view.
    package func raise(in parent: NodeView) {
        if let holder = liveHolder(in: &blockHolders, for: parent) {
            let frame = parent.laidOutBox
            if holder.frame != frame { holder.frame = frame }
            parent.bringSubviewToFront(holder)
        }
        if let holder = liveHolder(in: &cbHolders, for: parent) {
            let container = parent.container
            let frame = container.bounds
            if holder.frame != frame { holder.frame = frame }
            container.bringSubviewToFront(holder)
        }
    }

    func forget(_ id: UInt32, owner: NodeView? = nil, members: [NodeView] = [], destroyed: Bool = true) {
        var removed: Set<UInt32> = [], detach: [UIView] = [], affected: [ObjectIdentifier: FixedHolder] = [:]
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
        if affected[ObjectIdentifier(viewportHolder)] != nil { syncViewportHolderMount(in: presenter) }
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
        if viewportHolderMountedByOverlay {
            viewportHolder.removeFromSuperview()
            viewportHolderMountedByOverlay = false
        }
        for holder in blockHolders.values { holder.removeFromSuperview() }
        for holder in cbHolders.values { holder.removeFromSuperview() }
        blockHolders.removeAll()
        cbHolders.removeAll()
        holderOwners.removeAll()
    }

    private func resolve(_ spec: String, in presenter: Presenter) -> (FixedHolder, UInt32)? {
        let parts = spec.split(separator: ":")
        if parts.count == 2, parts[0] == "viewport", let parent = UInt32(parts[1]) {
            mountViewportHolderIfNeeded(in: presenter)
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
            let made = FixedHolder(frame: container.bounds)
            made.clipsToBounds = false
            container.addSubview(made)
            cbHolders[key] = made
            holderOwners[ObjectIdentifier(made)] = WeakNode(owner)
            raise(in: owner)
            return (made, parent)
        }
        return nil
    }

    private func placed(_ view: NodeView, in presenter: Presenter?) -> UIView {
        presenter?.flightHost.slot(of: view) ?? view
    }

    private func restore(_ view: NodeView, in presenter: Presenter, dirty: inout [ObjectIdentifier: FixedHolder]) {
        guard let old = mountedIn.removeValue(forKey: view.id) else { return }
        remove(view, from: old, in: presenter)
        dirty[ObjectIdentifier(old)] = old
        let slot = presenter.flightHost.slot(of: view)
        let target: UIView = slot ?? view
        guard let parent = authoredParents.removeValue(forKey: view.id)?.view,
              presenter.views[parent.id] === parent, target.superview !== parent.container else { return }
        if let holder = liveHolder(in: &blockHolders, for: parent), holder.paintPlane != nil, holder.superview === parent.container {
            parent.container.insertSubview(target, belowSubview: holder)
        } else { parent.container.addSubview(target) }
        if slot != nil { presenter.flightHost.regridSlots() } else { presenter.regrid(view) }
    }

    private func remove(_ view: NodeView, from holder: FixedHolder, in presenter: Presenter?) {
        holder.entries.removeAll { $0.view == nil || $0.view === view }
        let target = placed(view, in: presenter)
        if target.superview === holder { target.removeFromSuperview() }
    }

    private func reorder(_ holder: FixedHolder, in presenter: Presenter) {
        holder.entries.removeAll { $0.view == nil }
        holder.entries.sort { a, b in
            let ra = a.view?.rank ?? 0, rb = b.view?.rank ?? 0
            return ra != rb ? ra < rb : a.order < b.order
        }
        var i = 0
        for entry in holder.entries where !entry.exiting {
            guard let view = entry.view else { continue }
            let target = placed(view, in: presenter)
            if target.superview !== holder {
                holder.insertSubview(target, at: min(i, holder.subviews.count))
            } else if i < holder.subviews.count, holder.subviews[i] !== target {
                holder.insertSubview(target, at: i)
            }
            i += 1
        }
        holder.clearWhenEmpty = true
        PaintOrder.changed(holder)
    }

    private func mountViewportHolderIfNeeded(in presenter: Presenter) {
        guard viewportHolder.superview == nil, let host = presenter.viewport.superview else { return }
        if presenter.documentMount.superview === host {
            host.insertSubview(viewportHolder, aboveSubview: presenter.documentMount)
        } else {
            host.insertSubview(viewportHolder, aboveSubview: presenter.viewport)
        }
        viewportHolderMountedByOverlay = true
        presenter.placeViewportFixedHolder()
    }

    private func syncViewportHolderMount(in presenter: Presenter?) {
        if viewportHolder.subviews.isEmpty && viewportHolder.entries.isEmpty {
            if viewportHolderMountedByOverlay {
                viewportHolder.removeFromSuperview()
                viewportHolderMountedByOverlay = false
            }
        } else if let presenter {
            mountViewportHolderIfNeeded(in: presenter)
        }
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
        if plane != nil { owner.bringSubviewToFront(holder) }
        holder.setPaintPlane(plane)
    }
}
#endif
