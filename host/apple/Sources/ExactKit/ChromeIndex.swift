// Shared indexes for platform chrome; text runs never enter these sets.
/// Navigation, menus, segments, the toolbar, shortcuts and context panels
/// each used to read every view on every batch to find their own — a
/// navigation stack, a popover, a tab list — and a reader's rows are none of
/// those. A scrolling list applies a batch many times a second, so the passes
/// were a fifth of its long frames (LLP 1044 F4). They visit what this names.
package struct ChromeIndex {
    static let keys = ["navigationBack", "inert", "popover", "popovertarget",
                       "contextTarget", "contextPopover", "href", "toolbarPlacement", "accessibilityKeyShortcuts", "menuPlacement",
                       "commandfor", "swipeContent", "id", "accessibilityLive", "autofocus", "listStyle",
                       "accessibilityModal", "accessibilityDescribedBy", "accessibilityActions", "accessibilityLabelledBy", "accessibilityControls", "focusGuide", "statusBarStyle",
                       "systemBarsHidden", "tip", "draggable", "arrangement", "rowDisclosure",
                       "springload", "dropAccept", "dropReject"]
    /// Props a pass reads for one value. Every list row has a role and every
    /// `main` or `header` a tag, so these are indexed by that value, never by
    /// presence.
    static let values = [("role:tablist", "accessibilityRole", "tablist"), ("role:radiogroup", "accessibilityRole", "radiogroup"),
                         ("tag:dialog", "semanticTag", "dialog"), ("tag:header", "semanticTag", "header"),
                         ("role:status", "accessibilityRole", "status"), ("role:alert", "accessibilityRole", "alert"), ("role:menu", "accessibilityRole", "menu"),
                         ("type:checkbox", "type", "checkbox"), ("type:radio", "type", "radio"), ("type:select", "type", "select"),
                         ("type:range", "type", "range"), ("type:date", "type", "date"),
                         ("type:time", "type", "time"), ("type:datetime-local", "type", "datetime-local"),
                         ("type:button", "type", "button"), ("type:progress", "type", "progress"),
                         ("navigationSplit:placeholder", "navigationSplit", "placeholder")]
    private enum Rule {
        case presence(String)
        case values([String: String])
    }
    private static let rules: [String: Rule] = {
        var map: [String: Rule] = [:]
        for key in keys { map[key] = .presence(key) }
        for (name, key, value) in values {
            if case .values(var existing) = map[key] {
                existing[value] = name
                map[key] = .values(existing)
            } else {
                map[key] = .values([value: name])
            }
        }
        return map
    }()
    private var byKey: [String: Set<UInt32>] = [:]
    /// The buckets in `byKey` currently holding each indexed id. Plain views
    /// carry no chrome prop and stay absent from this map.
    private var keysOf: [UInt32: [String]] = [:]
    /// The views carrying each `id` value, and the values whose carriers
    /// changed since `takeChangedNames` — what resolves a name without
    /// reading every named view.
    private(set) package var named: [String: Set<UInt32>] = [:]
    var inlineNamed: [String: Set<UInt32>] = [:]
    func accessibilityID(_ name: String) -> UInt32? {
        named[name]?.min() ?? inlineNamed[name]?.min()
    }
    var inlineActionOwners = Set<UInt32>()
    /// Each parent's children and the roots as the batch's `children` and
    /// `roots` ops last stated them: the authored order, which UIKit and
    /// AppKit lose where a sheet, a tab or a lifted popover takes a view out
    /// of its place. It orders the carriers of one `id` (`Presenter.named`).
    private var children: [UInt32: [UInt32]] = [:]
    private var roots: [UInt32] = []
    /// The places `children` and `roots` hold: a walk visits no more.
    private var placed = 0
    mutating func place(_ parent: UInt32, _ ids: [UInt32]) {
        placed += ids.count - (children[parent]?.count ?? 0)
        children[parent] = ids.isEmpty ? nil : ids
        #if os(macOS)
        for (index, id) in ids.enumerated() { places[id] = (parent, index) }
        #endif
    }
    mutating func place(roots ids: [UInt32]) {
        placed += ids.count - roots.count
        roots = ids
        #if os(macOS)
        for (index, id) in ids.enumerated() { places[id] = (nil, index) }
        #endif
    }
    #if os(macOS)
    /// Where `children` or `roots` last put each node: its parent (none for a root) and its
    /// index there. An entry a later op made stale no longer matches those lists.
    private var places: [UInt32: (parent: UInt32?, index: Int)] = [:]
    /// `ids` in tree order, each placed by its indexes from a root down, so a few nodes are
    /// ordered without a walk of the tree. A node no root reaches goes last, by id.
    func inTreeOrder(_ ids: [UInt32]) -> [UInt32] {
        guard ids.count > 1 else { return ids }
        func path(_ id: UInt32) -> [Int]? {
            var path: [Int] = [], at = id
            while let place = places[at], path.count <= placed {
                let siblings = place.parent.map { children[$0] ?? [] } ?? roots
                guard place.index < siblings.count, siblings[place.index] == at else { return nil }
                path.append(place.index)
                guard let parent = place.parent else { return path.reversed() }
                at = parent
            }
            return nil
        }
        return ids.map { (id: $0, path: path($0)) }.sorted { a, b in
            switch (a.path, b.path) {
            case let (x?, y?): return x.lexicographicallyPrecedes(y)
            case (_?, nil): return true
            case (nil, _?): return false
            case (nil, nil): return a.id < b.id
            }
        }.map(\.id)
    }
    #endif
    mutating func unplace(_ id: UInt32) {
        if let gone = children.removeValue(forKey: id) { placed -= gone.count }
        #if os(macOS)
        places[id] = nil
        #endif
    }
    func childIDs(of id: UInt32) -> [UInt32] { children[id] ?? [] }
    /// Visits the nodes under the roots in tree order (preorder) until `done` answers true.
    func walk(until done: (UInt32) -> Bool) {
        var stack = Array(roots.reversed()), visited = 0
        while let id = stack.popLast() {
            if done(id) { return }
            visited += 1
            // A batch's commands follow its `children` ops, so no lookup sees a move half made.
            guard visited <= placed else { assertionFailure("a node's children hold its ancestor"); return }
            if let kids = children[id] { stack.append(contentsOf: kids.reversed()) }
        }
    }
    /// The views and paragraph runs carrying `name` as their `id`. An image in
    /// a paragraph's text is both, one id (LLP 1011.002).
    func carriers(_ name: String) -> Set<UInt32> {
        (named[name] ?? []).union(inlineNamed[name] ?? [])
    }
    private var nameOf: [UInt32: String] = [:]
    private var changedNames = Set<String>()
    private var changedAccessibilityNames = Set<String>()
    private var labelledByRefs: [UInt32: [String]] = [:]
    private var labelledByCarriers: [String: Set<UInt32>] = [:]
    private var popoverParentOf: [UInt32: UInt32] = [:]
    private var popoversByParent: [UInt32: Set<UInt32>] = [:]
    package private(set) var dropHandlerIDs = Set<UInt32>()
    package private(set) var dragoverHandlerIDs = Set<UInt32>()
    private static let dropEvents: Set<String> = ["dragenter", "dragover", "dragleave", "drop"]

    mutating func takeChangedNames() -> Set<String> {
        defer { changedNames.removeAll(keepingCapacity: true) }
        return changedNames
    }
    mutating func takeChangedAccessibilityNames() -> Set<String> {
        defer { changedAccessibilityNames.removeAll(keepingCapacity: true) }
        return changedAccessibilityNames
    }
    mutating func noteInlineNameChange(_ name: String) {
        changedAccessibilityNames.insert(name)
    }
    mutating func noteHandlers(_ id: UInt32, _ handlers: Set<String>) {
        if !handlers.isDisjoint(with: Self.dropEvents) {
            dropHandlerIDs.insert(id)
            if handlers.contains("dragover") { dragoverHandlerIDs.insert(id) } else { dragoverHandlerIDs.remove(id) }
        } else {
            dropHandlerIDs.remove(id)
            dragoverHandlerIDs.remove(id)
        }
    }
    private mutating func setLabelledBy(_ id: UInt32, _ value: String?) {
        let next = value.map(NodeView.idRefs) ?? []
        let old = labelledByRefs[id] ?? []
        guard old != next else { return }
        for ref in old {
            labelledByCarriers[ref]?.remove(id)
            if labelledByCarriers[ref]?.isEmpty == true { labelledByCarriers[ref] = nil }
        }
        if next.isEmpty {
            labelledByRefs.removeValue(forKey: id)
        } else {
            labelledByRefs[id] = next
            for ref in next { labelledByCarriers[ref, default: []].insert(id) }
        }
    }
    func affectedLabelledBy(changed: Set<UInt32>, changedNames: Set<String>, views: [UInt32: NodeView]) -> Set<UInt32> {
        guard let all = byKey["accessibilityLabelledBy"], !all.isEmpty else { return [] }
        var out = Set<UInt32>()
        for id in changed {
            if all.contains(id) { out.insert(id) }
            if let name = nameOf[id], let carriers = labelledByCarriers[name] { out.formUnion(carriers) }
            if let runs = views[id]?.inlineText, !runs.isEmpty {
                for run in runs {
                    if let name = run.props["id"], let carriers = labelledByCarriers[name] { out.formUnion(carriers) }
                }
            }
        }
        for name in changedNames {
            if let carriers = labelledByCarriers[name] { out.formUnion(carriers) }
        }
        return out
    }
    mutating func rename(_ id: UInt32, _ name: String?) {
        let old = nameOf[id]
        guard old != name else { return }
        if let old {
            named[old]?.remove(id)
            if named[old]?.isEmpty == true { named[old] = nil }
            changedNames.insert(old)
            changedAccessibilityNames.insert(old)
        }
        if let name {
            named[name, default: []].insert(id)
            changedNames.insert(name)
            changedAccessibilityNames.insert(name)
        }
        nameOf[id] = name
    }

    private mutating func setPopoverParent(_ id: UInt32, _ parent: UInt32?) {
        let prior = popoverParentOf[id]
        guard prior != parent else { return }
        if let prior {
            popoversByParent[prior]?.remove(id)
            if popoversByParent[prior]?.isEmpty == true { popoversByParent.removeValue(forKey: prior) }
        }
        if let parent {
            popoversByParent[parent, default: []].insert(id)
        }
        popoverParentOf[id] = parent
    }

    func popovers(forParent parent: UInt32) -> Set<UInt32> { popoversByParent[parent] ?? [] }
    var regionPopoverIDs: Dictionary<UInt32, UInt32>.Keys { popoverParentOf.keys }

    mutating func note(_ id: UInt32, props: [String: String]) {
        if props.isEmpty {
            if nameOf[id] != nil { rename(id, nil) }
            if labelledByRefs[id] != nil { setLabelledBy(id, nil) }
            if popoverParentOf[id] != nil { setPopoverParent(id, nil) }
            if let prior = keysOf.removeValue(forKey: id) {
                for bucket in prior { byKey[bucket]?.remove(id) }
            }
            return
        }
        var nextName: String?
        var nextLabelledBy: String?
        var isPopover = false
        var nextPopoverParent: UInt32?
        var nextBuckets: [String] = []
        for (key, value) in props {
            if key == "id" { nextName = value }
            if key == "accessibilityLabelledBy" { nextLabelledBy = value }
            if key == "popover" { isPopover = true }
            if key == "popoverParent" { nextPopoverParent = UInt32(value) }
            guard let rule = Self.rules[key] else { continue }
            switch rule {
            case .presence(let bucket):
                nextBuckets.append(bucket)
            case .values(let table):
                if let bucket = table[value] { nextBuckets.append(bucket) }
            }
        }
        if nextName != nil || nameOf[id] != nil { rename(id, nextName) }
        if nextLabelledBy != nil || labelledByRefs[id] != nil { setLabelledBy(id, nextLabelledBy) }
        let resolvedPopoverParent = isPopover ? nextPopoverParent : nil
        if resolvedPopoverParent != nil || popoverParentOf[id] != nil { setPopoverParent(id, resolvedPopoverParent) }
        if let prior = keysOf[id] {
            if prior == nextBuckets { return }
            for bucket in prior where !nextBuckets.contains(bucket) { byKey[bucket]?.remove(id) }
            for bucket in nextBuckets where !prior.contains(bucket) { byKey[bucket, default: []].insert(id) }
            keysOf[id] = nextBuckets.isEmpty ? nil : nextBuckets
        } else if !nextBuckets.isEmpty {
            for bucket in nextBuckets { byKey[bucket, default: []].insert(id) }
            keysOf[id] = nextBuckets
        }
    }
    /// `forget` for many at once: each member set is read once, not once an id.
    mutating func forget(all ids: Set<UInt32>) {
        var touched = Set<String>()
        for id in ids {
            if nameOf[id] != nil { rename(id, nil) }
            if labelledByRefs[id] != nil { setLabelledBy(id, nil) }
            if popoverParentOf[id] != nil { setPopoverParent(id, nil) }
            dropHandlerIDs.remove(id)
            dragoverHandlerIDs.remove(id)
            if let buckets = keysOf.removeValue(forKey: id) { touched.formUnion(buckets) }
        }
        for bucket in touched {
            guard let index = byKey.index(forKey: bucket), !byKey.values[index].isDisjoint(with: ids) else { continue }
            if byKey.values[index].count < ids.count { byKey.values[index] = byKey.values[index].filter { !ids.contains($0) } }
            else { byKey.values[index].subtract(ids) }
        }
    }
    mutating func forget(_ id: UInt32) {
        if nameOf[id] != nil { rename(id, nil) }
        if labelledByRefs[id] != nil { setLabelledBy(id, nil) }
        if popoverParentOf[id] != nil { setPopoverParent(id, nil) }
        dropHandlerIDs.remove(id)
        dragoverHandlerIDs.remove(id)
        if let buckets = keysOf.removeValue(forKey: id) {
            for bucket in buckets { byKey[bucket]?.remove(id) }
        }
    }
    package func ids(_ key: String) -> Set<UInt32> { byKey[key] ?? [] }
    /// Whether anything that can hide a view or make it inert is mounted:
    /// only the passes over these ever set either.
    var hidesOrInerts: Bool {
        ["navigationBack", "inert", "tag:dialog", "popover", "toolbarPlacement", "role:tablist", "role:radiogroup"]
            .contains { !(byKey[$0]?.isEmpty ?? true) }
    }
}
