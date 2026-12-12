// A node's `destroy` op on UIKit, and the subtree-once detachment of the
// views it releases (#3285): the op loop records them and calls
// `removeFromSuperview()` once per leaving subtree root instead of once per
// destroyed descendant.
#if os(iOS) || os(tvOS)
import UIKit
import ExactCore

extension Presenter {
    func destroyOne(_ id: UInt32, contextReferencesChanged: inout Bool, deferredDetaches: inout DeferredDetaches) {
        #if os(iOS)
        if let src = views[id] ?? leaving[id]?.view, src.props["contextPopover"] != nil || src.hasInlineContextPopover { contextReferencesChanged = true }
        #endif
        owners.applied(BatchOp(op: .destroy, nodeID: id))
        chrome.unplace(id)
        if let v = viewport as? Viewport { v.authoredBars[id] = nil; v.scrollportBars.remove(id); v.childLists[id] = nil }
        listRowDependencies?.forget(id)
        views[id]?.holdGone()
        elements.destroyed(id)
        stickies.forget(id); fixedOverlay.forget(id, owner: views[id] ?? leaving[id]?.view, members: leaving[id]?.members ?? [])
        tableGrid.forget(id)
        flightHost.forget(id)
        if flats.isFlat(id) { flats.destroy(id); return }
        if endExit(id) { return }
        if let view = views[id] { glassGroups.depart(view) }
        // A collection's retired row parks for the next of its shape.
        if let view = views[id], pool.retire(view) { return }
        let retained = views[id].map { modals.retainsRemovedView($0) || navigation.retainsRemovedView($0) } == true
        // Out of the map before out of the window: the editing-ended
        // notification removal fires finds no view to send for.
        guard let gone = release(id, { $0.forget() }) else { return }
        if !retained { deferredDetaches.record(gone) }
    }
}

struct DeferredDetaches {
    private var views: [NodeView] = []
    private var ids: Set<ObjectIdentifier> = []

    #if DEBUG
    /// Optional per-root detach observer used by unit tests to count `removeFromSuperview()` calls.
    nonisolated(unsafe) static var onDetachForTests: ((NodeView) -> Void)?
    /// Disables subtree coalescing to measure baseline per-node detachment in tests.
    nonisolated(unsafe) static var enabled = true
    #endif

    var isEmpty: Bool { views.isEmpty }

    func contains(_ view: UIView) -> Bool {
        ids.contains(ObjectIdentifier(view))
    }

    mutating func record(_ view: NodeView) {
        #if DEBUG
        if !Self.enabled {
            Self.onDetachForTests?(view)
            view.removeFromSuperview()
            return
        }
        #endif
        if ids.insert(ObjectIdentifier(view)).inserted {
            views.append(view)
        }
    }

    mutating func flush() {
        guard !views.isEmpty else { return }
        // Resign any destroyed view or embedded field still holding first responder
        // before detaching subtree roots, after every destroyed view has left `Presenter.views`.
        for view in views {
            if view.isFirstResponder { _ = view.resignFirstResponder() }
            if let field = view.field, field.isFirstResponder { _ = field.resignFirstResponder() }
            if let textArea = view.textArea, textArea.isFirstResponder { _ = textArea.resignFirstResponder() }
        }
        for view in views {
            guard view.superview != nil, !hasLeavingAncestor(view) else { continue }
            #if DEBUG
            Self.onDetachForTests?(view)
            #endif
            view.removeFromSuperview()
        }
        views.removeAll(keepingCapacity: false)
        ids.removeAll(keepingCapacity: false)
    }

    /// Walks raw `UIView.superview` links so intermediate wrappers (`UIScrollView`,
    /// `UIVisualEffectView.contentView`, clip boxes) under a destroyed ancestor still coalesce.
    private func hasLeavingAncestor(_ view: UIView) -> Bool {
        var ancestor = view.superview
        while let current = ancestor {
            if ids.contains(ObjectIdentifier(current)) { return true }
            ancestor = current.superview
        }
        return false
    }
}
#endif
