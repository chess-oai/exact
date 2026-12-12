// AppKit drag and spring-loading destinations (`DropClipView`, presenter type registration,
// and native text editors forwarding drag and spring-loading callbacks to `FileDrag` and
// `SpringLoadMac`; LLP 1094.000 D15, LLP 1094.002 D2, D4, D5).
#if os(macOS)
import AppKit

/// A scroller's clip view: the one `NSDraggingDestination` and
/// `NSSpringLoadingDestination` Exact registers for a scroller and the native
/// tables in it (LLP 1094.000 D15, LLP 1094.002 D5).
package class DropClipView: NSClipView, NSSpringLoadingDestination {
    weak var presenter: Presenter?
    package var registeredTypes: [NSPasteboard.PasteboardType] = [] {
        didSet {
            guard registeredTypes != oldValue else { return }
            if registeredTypes.isEmpty { unregisterDraggedTypes() }
            else { registerForDraggedTypes(registeredTypes) }
        }
    }
    package var isDestination: Bool {
        get { !registeredTypes.isEmpty }
        set {
            let types = presenter?.registeredDragTypes.isEmpty == false ? presenter!.registeredDragTypes : FileDrag.baseTypes
            registeredTypes = newValue ? types : []
        }
    }
    package override func draggingEntered(_ sender: NSDraggingInfo) -> NSDragOperation { FileDrag.moved(self, sender) ?? [] }
    package override func draggingUpdated(_ sender: NSDraggingInfo) -> NSDragOperation { FileDrag.moved(self, sender) ?? [] }
    package override func draggingExited(_ sender: NSDraggingInfo?) { FileDrag.exited(self, sender) }
    package override func performDragOperation(_ sender: NSDraggingInfo) -> Bool {
        if let result = FileDrag.perform(self, sender) { return result }
        FileDrag.unclaimedDrop(sender)
        return false
    }
    package override func draggingEnded(_ sender: NSDraggingInfo) { FileDrag.ended(sender) }

    // MARK: NSSpringLoadingDestination (LLP 1094.002 D5)
    package func springLoadingEntered(_ draggingInfo: NSDraggingInfo) -> NSSpringLoadingOptions {
        SpringLoadMac.entered(self, draggingInfo)
    }
    package func springLoadingUpdated(_ draggingInfo: NSDraggingInfo) -> NSSpringLoadingOptions {
        SpringLoadMac.updated(self, draggingInfo)
    }
    package func springLoadingHighlightChanged(_ draggingInfo: NSDraggingInfo) {
        SpringLoadMac.highlightChanged(draggingInfo)
    }
    package func springLoadingActivated(_ activated: Bool, draggingInfo: NSDraggingInfo) {
        SpringLoadMac.activated(activated, draggingInfo)
    }
    package func springLoadingExited(_ draggingInfo: NSDraggingInfo) {
        SpringLoadMac.exited(draggingInfo)
    }
}

/// Incremental index of live views carrying drag/drop handlers or props so
/// `Presenter.syncDragDestinations()` avoids walking every mounted view on
/// every batch.
struct DragDestinationIndex {
    var dropRuleNodes: Set<UInt32> = []
    var listenerNodes: Set<UInt32> = []
    var hoverNodes: Set<UInt32> = []
    var customTypeNodes: Set<UInt32> = []
    var registeredNodes: Set<UInt32> = []

    mutating func note(_ view: NodeView) {
        let id = view.id
        let p = view.props
        let hasDropRule = p["dropAccept"] != nil || p["dropReject"] != nil
        let hasSpring = p["springload"] != nil
        let hasDragEvent = !view.handlers.isEmpty && !view.handlers.isDisjoint(with: FileDrag.events)
        if hasDropRule { dropRuleNodes.insert(id) } else { dropRuleNodes.remove(id) }
        if hasDragEvent || hasSpring { listenerNodes.insert(id) } else { listenerNodes.remove(id) }
        if hasDropRule || hasSpring || view.handlers.contains("dragover") { hoverNodes.insert(id) } else { hoverNodes.remove(id) }
        if p["dataTransferType"] != nil || p["dropAccept"] != nil { customTypeNodes.insert(id) } else { customTypeNodes.remove(id) }
    }

    mutating func forget(_ id: UInt32) {
        dropRuleNodes.remove(id)
        listenerNodes.remove(id)
        hoverNodes.remove(id)
        customTypeNodes.remove(id)
        registeredNodes.remove(id)
    }

    mutating func forget(all ids: Set<UInt32>) {
        guard !dropRuleNodes.isEmpty || !listenerNodes.isEmpty || !hoverNodes.isEmpty
            || !customTypeNodes.isEmpty || !registeredNodes.isEmpty else { return }
        dropRuleNodes.subtract(ids)
        listenerNodes.subtract(ids)
        hoverNodes.subtract(ids)
        customTypeNodes.subtract(ids)
        registeredNodes.subtract(ids)
    }

    mutating func reset() {
        dropRuleNodes.removeAll()
        listenerNodes.removeAll()
        hoverNodes.removeAll()
        customTypeNodes.removeAll()
        registeredNodes.removeAll()
    }
}

extension Presenter {
    /// The presenter's drag types, the base types with the plan's literal custom types
    /// (`dragTypes`) and those its mounted nodes name, registered on every `DropClipView`
    /// and every `NodeView` outside one as the set changes (LLP 1094.002 D4, D5)
    func syncDragDestinations() {
        if !loggedDropRuleProps.isEmpty {
            loggedDropRuleProps = loggedDropRuleProps.filter { views[$0.key] != nil && dragIndex.dropRuleNodes.contains($0.key) }
        }
        if !dragIndex.dropRuleNodes.isEmpty {
            for id in dragIndex.dropRuleNodes.sorted() {
                guard let view = views[id] else { continue }
                let pair = (view.props["dropAccept"], view.props["dropReject"])
                let prev = loggedDropRuleProps[id]
                if prev?.0 != pair.0 || prev?.1 != pair.1 {
                    loggedDropRuleProps[id] = pair
                    for refusal in DragAccept.rule(of: view.props).refusals { session?.log(refusal) }
                }
            }
        }
        let listens = !dragIndex.listenerNodes.isEmpty
        let hovers = listens && !dragIndex.hoverNodes.isEmpty
        if hovers { FileDrag.hovering.add(self) } else if FileDrag.hovering.count > 0 { FileDrag.hovering.remove(self) }
        guard listens || dragDestinations || !dragIndex.registeredNodes.isEmpty else { return }

        if listens && planDragTypes == nil,
           let types = session?.runtime.command(["command": "dragTypes"])["types"] as? [String] {
            planDragTypes = types
        }
        var customSet = Set<String>()
        for ty in planDragTypes ?? [] {
            if let apple = DragAccept.appleCustomType(ty) { customSet.insert(apple) }
        }
        for id in dragIndex.customTypeNodes {
            guard let view = views[id] else { continue }
            if let ty = view.props["dataTransferType"], let apple = DragAccept.appleCustomType(ty) {
                customSet.insert(apple)
            }
            if let raw = view.props["dropAccept"] {
                let (rule, _) = DragAccept.parseDropAcceptBound(raw)
                for ty in rule.customTypes {
                    if let apple = DragAccept.appleCustomType(ty) { customSet.insert(apple) }
                }
            }
        }
        let desiredTypes: [NSPasteboard.PasteboardType] = listens
            ? FileDrag.baseTypes + customSet.sorted().map { NSPasteboard.PasteboardType($0) }
            : []

        let typesChanged = desiredTypes != registeredDragTypes || listens != dragDestinations
        dragDestinations = listens
        registeredDragTypes = desiredTypes
        if let rootClip = viewport.contentView as? DropClipView {
            rootClip.presenter = self
            rootClip.registeredTypes = desiredTypes
        }
        for id in scrollers {
            if let clip = views[id]?.scroll?.contentView as? DropClipView {
                clip.presenter = self
                clip.registeredTypes = desiredTypes
            }
        }
        for clip in dataTables.clips {
            clip.presenter = self
            clip.registeredTypes = desiredTypes
        }
        for id in dragIndex.listenerNodes.union(dragIndex.registeredNodes) {
            if let view = views[id] {
                view.syncDropTypes(types: desiredTypes)
            } else {
                dragIndex.registeredNodes.remove(id)
            }
        }
        sidebar.syncDragTypes(desiredTypes)
        if listens || typesChanged { FileDrag.owe() }
    }

    /// Whether `node`'s verdict on `info` is copy, for the sidebar's spring loading in `ExactNavigation`
    package func acceptsDrag(_ node: NodeView, _ info: NSDraggingInfo) -> Bool {
        FileDrag.accepts(node, info)
    }

    /// Whether `node` or an authored drop ancestor takes drag events, for sidebar registration in `ExactNavigation`
    package func nodeTakesDrag(_ node: NodeView) -> Bool {
        !node.handlers.isDisjoint(with: FileDrag.events) || NodeView.dropTarget(node) != nil
    }
}

// The native text editors forward their drag callbacks (LLP 1094.002 D2, D4, D5). Where Exact takes the drag
// or refuses it, Exact answers and `super` is not called; where Exact leaves the editor its native editing
// (`nil`), `super` answers and its result settles `OwnDrag`. `NSSpringLoadingDestination` goes to
// `SpringLoadMac`, which offers no spring loading while native editing owns the drag.
extension TextArea: NSSpringLoadingDestination {
    package override func draggingEntered(_ sender: NSDraggingInfo) -> NSDragOperation { FileDrag.moved(self, sender) ?? super.draggingEntered(sender) }
    package override func draggingUpdated(_ sender: NSDraggingInfo) -> NSDragOperation { FileDrag.moved(self, sender) ?? super.draggingUpdated(sender) }
    package override func draggingExited(_ sender: NSDraggingInfo?) { FileDrag.exited(self, sender); super.draggingExited(sender) }
    package override func prepareForDragOperation(_ sender: NSDraggingInfo) -> Bool { FileDrag.prepare(self, sender) ?? super.prepareForDragOperation(sender) }
    package override func performDragOperation(_ sender: NSDraggingInfo) -> Bool {
        if let taken = FileDrag.performOnField(self, sender) { return taken }
        let ok = super.performDragOperation(sender)
        FileDrag.nativeFieldPerformed(sender, delivered: ok)
        return ok
    }
    package override func concludeDragOperation(_ sender: NSDraggingInfo?) { FileDrag.concludeOnField(self, sender) { super.concludeDragOperation(sender) } }
    package func springLoadingEntered(_ draggingInfo: NSDraggingInfo) -> NSSpringLoadingOptions { SpringLoadMac.entered(self, draggingInfo) }
    package func springLoadingUpdated(_ draggingInfo: NSDraggingInfo) -> NSSpringLoadingOptions { SpringLoadMac.updated(self, draggingInfo) }
    package func springLoadingHighlightChanged(_ draggingInfo: NSDraggingInfo) { SpringLoadMac.highlightChanged(draggingInfo) }
    package func springLoadingActivated(_ activated: Bool, draggingInfo: NSDraggingInfo) { SpringLoadMac.activated(activated, draggingInfo) }
    package func springLoadingExited(_ draggingInfo: NSDraggingInfo) { SpringLoadMac.exited(draggingInfo) }
}

extension FieldEditor: NSSpringLoadingDestination {
    override func draggingEntered(_ sender: NSDraggingInfo) -> NSDragOperation { FileDrag.moved(self, sender) ?? super.draggingEntered(sender) }
    override func draggingUpdated(_ sender: NSDraggingInfo) -> NSDragOperation { FileDrag.moved(self, sender) ?? super.draggingUpdated(sender) }
    override func draggingExited(_ sender: NSDraggingInfo?) { FileDrag.exited(self, sender); super.draggingExited(sender) }
    override func prepareForDragOperation(_ sender: NSDraggingInfo) -> Bool { FileDrag.prepare(self, sender) ?? super.prepareForDragOperation(sender) }
    override func performDragOperation(_ sender: NSDraggingInfo) -> Bool {
        if let taken = FileDrag.performOnField(self, sender) { return taken }
        let ok = super.performDragOperation(sender)
        FileDrag.nativeFieldPerformed(sender, delivered: ok)
        return ok
    }
    override func concludeDragOperation(_ sender: NSDraggingInfo?) { FileDrag.concludeOnField(self, sender) { super.concludeDragOperation(sender) } }
    func springLoadingEntered(_ draggingInfo: NSDraggingInfo) -> NSSpringLoadingOptions { SpringLoadMac.entered(self, draggingInfo) }
    func springLoadingUpdated(_ draggingInfo: NSDraggingInfo) -> NSSpringLoadingOptions { SpringLoadMac.updated(self, draggingInfo) }
    func springLoadingHighlightChanged(_ draggingInfo: NSDraggingInfo) { SpringLoadMac.highlightChanged(draggingInfo) }
    func springLoadingActivated(_ activated: Bool, draggingInfo: NSDraggingInfo) { SpringLoadMac.activated(activated, draggingInfo) }
    func springLoadingExited(_ draggingInfo: NSDraggingInfo) { SpringLoadMac.exited(draggingInfo) }
}

extension Field: NSSpringLoadingDestination {
    override func draggingEntered(_ sender: NSDraggingInfo) -> NSDragOperation { FileDrag.moved(self, sender) ?? super.draggingEntered(sender) }
    override func draggingUpdated(_ sender: NSDraggingInfo) -> NSDragOperation { FileDrag.moved(self, sender) ?? super.draggingUpdated(sender) }
    override func draggingExited(_ sender: NSDraggingInfo?) { FileDrag.exited(self, sender); super.draggingExited(sender) }
    override func prepareForDragOperation(_ sender: NSDraggingInfo) -> Bool { FileDrag.prepare(self, sender) ?? super.prepareForDragOperation(sender) }
    override func performDragOperation(_ sender: NSDraggingInfo) -> Bool {
        if let taken = FileDrag.performOnField(self, sender) { return taken }
        let ok = super.performDragOperation(sender)
        FileDrag.nativeFieldPerformed(sender, delivered: ok)
        return ok
    }
    override func concludeDragOperation(_ sender: NSDraggingInfo?) { FileDrag.concludeOnField(self, sender) { super.concludeDragOperation(sender) } }
    func springLoadingEntered(_ draggingInfo: NSDraggingInfo) -> NSSpringLoadingOptions { SpringLoadMac.entered(self, draggingInfo) }
    func springLoadingUpdated(_ draggingInfo: NSDraggingInfo) -> NSSpringLoadingOptions { SpringLoadMac.updated(self, draggingInfo) }
    func springLoadingHighlightChanged(_ draggingInfo: NSDraggingInfo) { SpringLoadMac.highlightChanged(draggingInfo) }
    func springLoadingActivated(_ activated: Bool, draggingInfo: NSDraggingInfo) { SpringLoadMac.activated(activated, draggingInfo) }
    func springLoadingExited(_ draggingInfo: NSDraggingInfo) { SpringLoadMac.exited(draggingInfo) }
}
#endif
