#if os(macOS)
import AppKit

extension Presenter {
    /// Syncs `container`'s node children to `mounted` and orders `want`, inserting
    /// newly mounted views at their target sibling slot so `orderChildren` avoids
    /// invoking AppKit `sortSubviews` across an already-ordered container.
    func placeChildren(_ want: [NodeView], mounted: [NodeView], in container: NSView, under parent: NodeView? = nil, reparented: inout Set<UInt32>) {
        let wanted = Set(want.map { ObjectIdentifier($0) })
        for node in NodeView.structural(container.subviews) where !wanted.contains(ObjectIdentifier(node)) && !isLeaving(node) && !teardown.holds(node) {
            reparented.insert(node.id)
            node.removeFromSuperview()
        }
        func mountedView(for node: NodeView) -> NSView? {
            if node.superview === container { return node }
            if let slot = flightHost.slot(of: node), slot.superview === container { return slot }
            return nil
        }
        var lastInContainer: NSView?
        for (index, child) in mounted.enumerated() {
            if let existing = mountedView(for: child) {
                lastInContainer = existing
                continue
            }
            reparented.insert(child.id)
            child.rejoinUnderHold()
            child.prepareToMount(under: parent)
            if let prev = lastInContainer {
                container.addSubview(child, positioned: .above, relativeTo: prev)
            } else if let next = mounted[(index + 1)...].lazy.compactMap(mountedView(for:)).first {
                container.addSubview(child, positioned: .below, relativeTo: next)
            } else {
                container.addSubview(child)
            }
            lastInContainer = child
            regrid(child)
        }
        orderChildren(want, in: container)
    }

    package func orderChildren(_ children: [NodeView], in container: NSView) {
        // Detaching a retained child clears AppKit's first responder. Sort
        // in place; a flight's slot stands for its lifted child (LLP 1013.000).
        // Exit ghosts and held subtrees keep their slots rather than forcing
        // AppKit to reorder large retiring subtrees.
        let wanted = Set(children.map(ObjectIdentifier.init))
        let current = container.subviews
        var ordered: [NSView] = children.compactMap { child in
            if child.superview === container { return child }
            guard let slot = flightHost.slot(of: child), slot.superview === container else { return nil }
            return slot
        }
        let placed = Set(ordered.map(ObjectIdentifier.init))
        let peers = current.filter { $0 is NodeView || $0 is FlightSlot }
        func keepsSlot(_ node: NodeView) -> Bool {
            node.paintGhost || node.held
        }
        for (index, child) in peers.enumerated() where !placed.contains(ObjectIdentifier(child)) {
            if child is FlightSlot || (child as? NodeView).map(keepsSlot) == true {
                ordered.insert(child, at: min(index, ordered.count))
            }
        }
        let trailing = current.filter { ($0 as? NodeView).map { !keepsSlot($0) } == true && !wanted.contains(ObjectIdentifier($0)) }
        let native = current.filter { !($0 is NodeView) && !($0 is FlightSlot) }
        ordered = native.filter { !($0 is DataTableScrollView) && !($0 is FixedHolder) }
            + ordered + trailing
            + native.filter { $0 is DataTableScrollView }
            + native.filter { $0 is FixedHolder }
        guard !ordered.elementsEqual(current, by: { $0 === $1 }) else { return }
        var ranks = Dictionary(uniqueKeysWithValues: ordered.enumerated().map { (ObjectIdentifier($0.element), $0.offset) })
        withUnsafeMutablePointer(to: &ranks) { context in
            container.sortSubviews({ left, right, raw in
                let order = raw!.assumingMemoryBound(to: [ObjectIdentifier: Int].self).pointee
                let a = order[ObjectIdentifier(left)]!, b = order[ObjectIdentifier(right)]!
                return a < b ? .orderedAscending : a > b ? .orderedDescending : .orderedSame
            }, context: context)
        }
    }
}
#endif
