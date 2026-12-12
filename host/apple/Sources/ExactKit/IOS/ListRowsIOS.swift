// Which batches change nothing the route and bar projection reads (iOS,
// tvOS): a virtualized list's rows and a scroll view's content, which a
// fling's fills build, move and drop many times a second and a playhead
// redraws eight times a second, and what a route holds below its own
// children, such as a field echoing each key typed in it.
#if os(iOS) || os(tvOS)
import UIKit

extension NodeView {
    /// A list whose rows are cells: Contract's mark (RowCellsIOS.swift).
    package var hasRowCells: Bool { kind == "list" && props["listRows"] == "true" }
    var holdsRows: Bool { kind == "list" || kind == "scroll" }
    /// A swipe row (`swipeContent`) whose `overflow-y` is `hidden` or `clip`: a row's body that a
    /// reader scrolls only sideways, which the status bar never takes (`scrollsToTopTarget`).
    var sidewaysSwipeRow: Bool { Self.sidewaysSwipeRow(swipe: swipeOwner, overflowY: style["overflow_y"]?.string) }
    static func sidewaysSwipeRow(swipe: Bool, overflowY: String?) -> Bool { swipe && (overflowY == "hidden" || overflowY == "clip") }
}

extension Batch {
    /// Whether it changes a node: an op, or a control's new contents (`controlReads`).
    var changesNodes: Bool { !ops.isEmpty || controlReads?.isEmpty == false }
}

extension BatchOp {
    /// Whether this create or style gives its node a vertically scrolling scroll view (`NodeView.scrollsVertically`).
    /// A style op names no kind: `restyled` is the node it restyles.
    fileprivate func makesVerticalScroller(restyled: NodeView?) -> Bool { overflowScrolls(["overflow_y"], restyled: restyled) }
    /// Whether this create or style can make its node a scroller (`NodeView.scroll`).
    fileprivate func makesScroller(restyled: NodeView?) -> Bool {
        (op == .create && (kind == "list" || kind == "scroll")) || overflowScrolls(["overflow_x", "overflow_y"], restyled: restyled)
    }
    /// Whether the overflow it sets on one of `axes` makes a scroll view (`NodeView.syncScroll`): a text control's
    /// editor scrolls itself.
    private func overflowScrolls(_ axes: [String], restyled: NodeView?) -> Bool {
        guard op == .create || op == .style, !NodeView.isTextControl(op == .create ? kind : restyled?.kind ?? "") else { return false }
        return axes.contains { ["auto", "scroll"].contains(style[$0]?.string ?? "") }
    }
}

/// Per-node child dependence for one watched node set: every node holding a watched
/// node, and per node the direct children holding one plus the prefix through the last.
/// A list's children are its rows.
final class RowWatch {
    struct ListState {
        let rows: Set<UInt32>, prefix: [UInt32], prefixSet: Set<UInt32>, unindexed: Bool
        var hasWatched: Bool { unindexed || !rows.isEmpty }
    }

    static let walkLimit = 512
    /// Every node that is, or is an authored ancestor of, a watched node.
    let holders: Set<UInt32>
    /// Whether a watched node lies deeper than `walkLimit`, so `holders` lacks its ancestors above that depth.
    let overflowed: Bool
    /// Per holder, its direct authored children that hold a watched node, lifted ones included.
    private let holdingChildren: [UInt32: Set<UInt32>]
    private var lists: [ObjectIdentifier: ListState] = [:]

    init(_ watched: Set<UInt32>, presenter: Presenter) {
        var holders = Set<UInt32>(), holdingChildren: [UInt32: Set<UInt32>] = [:], overflowed = false
        holders.reserveCapacity(watched.count * 2)
        for id in watched {
            guard let start = presenter.views[id] else { continue }
            var prevNode: NodeView?
            let ok = presenter.walkAuthoredAncestors(from: start, includeSelf: true) { n in
                if let child = prevNode { holdingChildren[n.id, default: []].insert(child.id) }
                prevNode = n
                return holders.insert(n.id).inserted
            }
            if !ok { overflowed = true }
        }
        self.holders = holders; self.holdingChildren = holdingChildren; self.overflowed = overflowed
    }

    /// `list`'s children that hold a watched node and the prefix through the last of them, or `unindexed` where its
    /// authored children (`authoredChildIDs`) do not list each of them.
    func state(of list: NodeView, presenter: Presenter) -> ListState {
        let key = ObjectIdentifier(list)
        if let known = lists[key] { return known }
        let rows = holdingChildren[list.id] ?? []
        var unindexed = overflowed, prefix: [UInt32] = []
        if !rows.isEmpty, !unindexed {
            let now = presenter.authoredChildIDs(of: list)
            var remaining = rows, lastIndex = -1
            for (index, childID) in now.enumerated() where rows.contains(childID) {
                remaining.remove(childID); lastIndex = index
            }
            if !remaining.isEmpty { unindexed = true }
            else { prefix = Array(now[...lastIndex]) }
        }
        let prefixSet = Set(prefix)
        assert(rows.isEmpty ? prefix.isEmpty : (unindexed || (!prefix.isEmpty && rows.contains(prefix.last!) && rows.isSubset(of: prefixSet))))
        let state = ListState(rows: rows, prefix: prefix, prefixSet: prefixSet, unindexed: unindexed)
        lists[key] = state
        return state
    }

    /// Whether a list-level op leaves every watched row untouched and introduces none. Any node's `children` op is
    /// judged as a list's, its children as rows.
    func acceptsListOp(_ list: NodeView, _ op: borrowing BatchOp, presenter: Presenter,
                       acceptsPrefix: (UInt32) -> Bool = { _ in true },
                       acceptsTail: (UInt32) -> Bool) -> Bool {
        let s = state(of: list, presenter: presenter)
        switch op.op {
        case .children:
            guard !s.unindexed, op.ids.count >= s.prefix.count else { return false }
            // `FixedOverlay.restore` appends an unlifted row at the end until the next `children` op.
            if !s.prefix.isEmpty {
                var at = 0, past = false
                for node in list.stayingChildNodes {
                    guard s.prefixSet.contains(node.id) else { past = true; continue }
                    guard !past else { return false }
                    while at < s.prefix.count, s.prefix[at] != node.id { at += 1 }
                    guard at < s.prefix.count else { return false }
                    at += 1
                }
            }
            for i in s.prefix.indices where op.ids[i] != s.prefix[i] || !acceptsPrefix(op.ids[i]) { return false }
            for i in s.prefix.count..<op.ids.count where holders.contains(op.ids[i]) || !acceptsTail(op.ids[i]) { return false }
            return true
        case .content:
            guard !s.unindexed else { return false }
            return s.rows.isEmpty || (CGPoint(x: op.x, y: op.y) == list.contentOrigin
                && op.fitHeight.map { CGFloat($0) } == list.fitContentHeight)
        case .frame, .rank, .fieldContent: return !s.hasWatched
        default: return false
        }
    }
}

/// Stable projection inputs survive row fills; a batch that can change them
/// discards the cache before and after it applies.
package final class ListRowDependencies {
    /// Where an op's node sits: outside every list's rows; a layout box with no view, which
    /// nothing here reads; or in `row` of list `owner`, at or under a projected node or not.
    enum RowLoc {
        case outside, viewless, inList(owner: UInt32, row: UInt32, projected: Bool)
        var owner: UInt32? { if case .inList(let o, _, _) = self { return o }; return nil }
    }

    /// What the menu pass reads, built when a batch asks whether it may skip that pass, and dropped when menus sync
    /// during a row fill, which keeps the rest (`invalidateMenus`).
    final class MenuDependencies {
        let allInvoked: Set<String>, menuNodes: Set<UInt32>, menuLabelNodes: Set<UInt32>
        let menuWatch: RowWatch
        var hasMenus: Bool { !menuNodes.isEmpty }
        private var listAllMenus: [ObjectIdentifier: Bool] = [:]

        init(_ presenter: Presenter) {
            let chrome = presenter.chrome, views = presenter.views
            var allInvoked = Set<String>()
            for key in ["commandfor", "popovertarget"] {
                for id in chrome.ids(key) {
                    guard let invoker = views[id], let name = invoker.props[key], !name.isEmpty else { continue }
                    allInvoked.insert(name)
                }
            }
            func addNamed(_ names: Set<String>, to set: inout Set<UInt32>) {
                for name in names {
                    set.formUnion(chrome.named[name] ?? [])
                    for runID in chrome.inlineNamed[name] ?? [] { if let host = presenter.textHost(runID) { set.insert(host.id) } }
                }
            }
            // Only menu/dialog/invoker containers read descendant `aria-labelledby`; `contextPopover` and `href` carriers do not.
            var labelContainers = ["popover", "popovertarget", "commandfor", "tag:dialog", "role:menu"].reduce(into: Set<UInt32>()) { $0.formUnion(chrome.ids($1)) }
            addNamed(allInvoked, to: &labelContainers)
            var menuLabels = Set<String>()
            if !labelContainers.isEmpty {
                for id in chrome.ids("accessibilityLabelledBy") {
                    guard let carrier = views[id], let refs = carrier.props["accessibilityLabelledBy"], !refs.isEmpty else { continue }
                    if presenter.anyAuthoredAncestor(from: carrier, includeSelf: true, { labelContainers.contains($0.id) }) {
                        menuLabels.formUnion(NodeView.idRefs(refs))
                    }
                }
            }
            allInvoked.formUnion(menuLabels)
            var menuLabelNodes = Set<UInt32>()
            addNamed(menuLabels, to: &menuLabelNodes)
            var menuNodes = labelContainers
            menuNodes.formUnion(chrome.ids("contextPopover"))
            menuNodes.formUnion(chrome.ids("href"))
            menuNodes.formUnion(presenter.inlineMenuTexts)
            menuNodes.formUnion(menuLabelNodes)
            assert(allInvoked.isEmpty || !menuNodes.isEmpty)
            self.allInvoked = allInvoked; self.menuNodes = menuNodes; self.menuLabelNodes = menuLabelNodes
            self.menuWatch = RowWatch(menuNodes, presenter: presenter)
        }

        /// Whether `MenuHost.sync` reads every row of `list`: a popover or dialog scroll,
        /// a `role="group"` menu section under one, or a list inside an invoker or menu label.
        func listReadsAllMenus(_ list: NodeView, presenter: Presenter) -> Bool {
            let key = ObjectIdentifier(list)
            if let known = listAllMenus[key] { return known }
            var direct = true
            let result = menuNodes.contains(list.id) || presenter.anyAuthoredAncestor(from: list) { n in
                defer { direct = false }
                return n.props["popovertarget"] != nil || n.props["commandfor"] != nil
                    || n.props["semanticTag"] == "dialog" || menuLabelNodes.contains(n.id)
                    || (direct && list.isMenuSection && menuNodes.contains(n.id))
            }
            listAllMenus[key] = result
            return result
        }
    }

    let back: String?, byID: Set<String>, readNamed: Set<String>
    let readWatch: RowWatch
    /// Nodes whose children `firstVerticalScroller` reads, mapped to its remaining depth budget (LLP 1115.000 D11.1).
    let searched: [UInt32: Int]
    var lists: [ObjectIdentifier: Bool] = [:], locs: [UInt32: RowLoc] = [:]
    private var cachedMenus: MenuDependencies?
    let scrollers: Set<UInt32>, nestedScrollers: Bool
    #if DEBUG
    package var detachWalkSteps = 0
    #endif

    func invalidateMenus() { cachedMenus = nil }
    func menus(in presenter: Presenter) -> MenuDependencies {
        if let cachedMenus { return cachedMenus }
        let built = MenuDependencies(presenter)
        cachedMenus = built
        return built
    }

    /// Read with everything under it: a header's or bottom toolbar's items, a tab's face,
    /// a tablist's segments, the Back control's title, and, by id, a label or a bar item's target.
    static func readsInside(_ props: [String: String], back: String?, named: Set<String> = []) -> Bool {
        props["semanticTag"] == "header" || props["toolbarPlacement"] == "bottom"
            || ["tab", "tablist", "radiogroup"].contains(props["accessibilityRole"] ?? "")
            || (props["accessibilityRole"] == "radio" && props["type"] != "radio")
            || (back != nil && props["id"] == back)
            || (!named.isEmpty && props["id"].map(named.contains) == true)
    }

    static func setsStaticMenuProps(_ p: [String: String]) -> Bool {
        p["popover"] != nil || p["popovertarget"] != nil || p["commandfor"] != nil
            || p["contextPopover"] != nil || p["href"] != nil || p["semanticTag"] == "dialog"
            || p["accessibilityRole"] == "menu"
    }

    static func setsMenuProps(_ p: [String: String], invoked: Set<String>) -> Bool {
        setsStaticMenuProps(p) || p["id"].map(invoked.contains) == true
    }

    /// `routeTargets`: the ids routes name an element by, their content scroller (`navigationScroll`) and a
    /// popover's anchor (`navigationPopoverAnchor`).
    init(_ presenter: Presenter, routeTargets: Set<String>) {
        #if DEBUG
        presenter.listRowDependencyBuilds += 1
        #endif
        let navigation = presenter.navigation, chrome = presenter.chrome, views = presenter.views
        let back = NavigationBack.name(navigation.container?.props["navigationBack"])
        // Live invoker targets; a route header or bottom-toolbar item reads its target whole (`HeaderShape.Item`).
        var invoked = Set<String>()
        for key in ["commandfor", "popovertarget"] {
            for id in chrome.ids(key) {
                guard let invoker = views[id], let name = invoker.props[key], !name.isEmpty else { continue }
                var inBar = false, onRoute = false
                let ok = presenter.walkAuthoredAncestors(from: invoker) { n in
                    if inBar, n.props["navigationKey"] != nil { onRoute = true; return false }
                    inBar = n.props["semanticTag"] == "header" || n.props["toolbarPlacement"] == "bottom"
                    return true
                }
                if onRoute || !ok { invoked.insert(name) }
            }
        }
        func addNamed(_ names: Set<String>, to set: inout Set<UInt32>) {
            for name in names {
                set.formUnion(chrome.named[name] ?? [])
                for runID in chrome.inlineNamed[name] ?? [] { if let host = presenter.textHost(runID) { set.insert(host.id) } }
            }
        }
        // `aria-labelledby` targets that a bar item, tab, or segment reads.
        var readLabels = Set<String>()
        for id in chrome.ids("accessibilityLabelledBy") {
            guard let carrier = views[id], let refs = carrier.props["accessibilityLabelledBy"], !refs.isEmpty else { continue }
            if presenter.anyAuthoredAncestor(from: carrier, includeSelf: true, { Self.readsInside($0.props, back: back, named: invoked) }) {
                readLabels.formUnion(NodeView.idRefs(refs))
            }
        }
        // Ids the projection finds by without reading inside: `routeTargets` and a header search's `aria-controls`.
        var byID = routeTargets
        for id in chrome.ids("accessibilityControls") {
            guard let node = views[id], node.kind == "input", node.props["type"] == "search",
                  let names = node.props["accessibilityControls"],
                  presenter.anyAuthoredAncestor(from: node, { $0.props["semanticTag"] == "header" }) else { continue }
            byID.formUnion(names.split(whereSeparator: \.isWhitespace).map(String.init))
        }
        var read = chrome.ids("role:tablist").union(chrome.ids("role:radiogroup")).union(chrome.ids("navigationBack"))
        for name in [back].compactMap({ $0 }) + Array(byID) { read.formUnion(chrome.named[name] ?? []) }
        addNamed(readLabels, to: &read)
        read.formUnion(navigation.routeSurfaces.keys)
        self.back = back; self.byID = byID; self.readNamed = invoked.union(readLabels)
        var searched: [UInt32: Int] = [:]
        for surface in navigation.routeSurfaces.values where (surface.node.props["navigationScroll"] ?? "").isEmpty {
            var readAt: [(UInt32, Int)] = []
            let hit = Presenter.firstVerticalScroller(under: surface.node) { readAt.append(($0.id, $1)) }
            let limit = hit != nil ? (readAt.last?.1 ?? 0) + 1 : Presenter.contentScrollerMaxDepth
            for (id, depth) in readAt { searched[id] = max(searched[id] ?? 0, limit - depth) }
        }
        self.searched = searched
        // Every vertical scroller `firstVerticalScroller` can reach, since whether each is shown and scrolls decides
        // which it selects. Where a scroller sits is the kernel's to judge: the scrollers a route registers on its edges
        // arrive as an `edgeScrollers` op, which takes the full path.
        if !searched.isEmpty {
            for id in presenter.scrollers {
                guard let scroller = views[id], scroller.scrollsVertically,
                      presenter.reachesSearched(from: scroller, includeSelf: false, searched: searched) else { continue }
                read.insert(id)
            }
        }
        self.readWatch = RowWatch(read, presenter: presenter)
        let pageScrollers = presenter.pageScrollers
        scrollers = pageScrollers
        // Read in the authored tree, where rows are found: a fixed-position scroller is held outside its row.
        nestedScrollers = pageScrollers.contains { id in
            views[id].map { presenter.anyAuthoredAncestor(from: $0) { presenter.collections.owns($0.id) } } == true
        }
    }

    /// Drops where `id` was found and, given `flats`, where the flat leaves that move with it were.
    func forget(_ id: UInt32, flats: FlatLeaves? = nil) {
        var stack = [id], steps = 0
        let limit = (flats?.leaves.count ?? 0) + 1
        while steps < limit, let cur = stack.popLast() {
            steps += 1
            locs.removeValue(forKey: cur)
            // A box's recorded children can still name a leaf another box adopted, until the box's own op
            // arrives: a leaf moves with the one box it names as its parent.
            if let flats, flats.isFlat(cur), let kids = flats.children(of: cur) {
                stack.append(contentsOf: kids.lazy.filter { flats.parent(of: $0) == cur })
            }
        }
        assert(stack.isEmpty, "flat leaves' parents form a tree")
    }
}

extension Presenter {
    /// Bound for climbing nested row owners (`rowLoc` and `inListRows`).
    private static let maxRowOwnerDepth = 64

    /// The scrollers the page passes read (`isPageScroller`).
    var pageScrollers: Set<UInt32> { scrollers.filter { views[$0].map(isPageScroller) ?? true } }

    /// Whether the page passes read scroller `node`: every one but a visible sideways swipe row
    /// (`sidewaysSwipeRow`) at its block-axis origin with no saved hidden position and not following
    /// its end (`captureScrollPosition`, `applyPendingScroll`). A script's `scrollTop` can move one
    /// away from its origin, and hiding or restoring its layout box saves or consumes `hiddenScroll`.
    func isPageScroller(_ node: NodeView) -> Bool {
        guard node.sidewaysSwipeRow else { return true }
        return node.props["scrollFollowEnd"] == "true"
            || node.hiddenScroll != nil
            || !node.hasLayoutBox
            || node.scrollView.map(node.awayFromScrollOrigin) == true
    }

    /// `node`'s scroll backend changed: a scroll view made, replaced or given up. The next batch runs the page passes
    /// and builds the rows cache again, unless the passes leave the scroller (`isPageScroller`) and no edge
    /// registration names it (`registersEdge`, or `registeredEdge` read before the outgoing backend was cleared):
    /// a swipe row's scroll view, made by a touch or a fill, changes neither.
    func scrollBackendChanged(_ node: NodeView, registeredEdge: Bool = false) {
        if registeredEdge || isPageScroller(node) || registersEdge(node) {
            pageGeometryOwed = true
            listRowDependencies = nil
        }
        navigation.scrollBackendChanged(node)
        if registeredEdge, !applying { reachPageEdges() }
    }

    /// Walks authored `NodeView` ancestors from `start`, stopping when `visit`
    /// returns `false`. Returns `false` if `RowWatch.walkLimit` is reached.
    func walkAuthoredAncestors(from start: UIView, includeSelf: Bool = false,
                               _ visit: (NodeView) -> Bool) -> Bool {
        var up: UIView? = start, first = true, steps = 0
        while let u = up, steps < RowWatch.walkLimit {
            steps += 1
            let next: UIView?
            if let n = u as? NodeView {
                if (!first || includeSelf), !visit(n) { return true }
                next = fixedOverlay.authoredParent(of: n) ?? authoredParent(of: n)
            } else { next = authoredParent(of: u) }
            first = false
            up = next === u ? u.superview : next
        }
        return up == nil
    }

    /// Whether a node `initialDepth` edges below `start` reaches `searched` within the
    /// depth `firstVerticalScroller` reads, stopping at a shown in-tree vertical scroller.
    fileprivate func reachesSearched(from start: NodeView, includeSelf: Bool,
                                     initialDepth: Int = 0, searched: [UInt32: Int]) -> Bool {
        var dist = includeSelf ? initialDepth : initialDepth + 1, hit = false
        let ok = walkAuthoredAncestors(from: start, includeSelf: includeSelf) { n in
            defer { dist += 1 }
            if dist >= Presenter.contentScrollerMaxDepth { return false }
            if let budget = searched[n.id], dist <= budget { hit = true; return false }
            return dist == 0 || n.scrollView == nil || !n.scrollsVertically
                || n.isHidden || fixedOverlay.authoredParent(of: n) != nil
        }
        return hit || !ok
    }

    /// True if any authored ancestor matches or `RowWatch.walkLimit` is reached.
    fileprivate func anyAuthoredAncestor(from start: NodeView, includeSelf: Bool = false, _ match: (NodeView) -> Bool) -> Bool {
        var hit = false
        return !walkAuthoredAncestors(from: start, includeSelf: includeSelf) {
            if match($0) { hit = true; return false }
            return true
        } || hit
    }

    /// Whether `view` is a live direct authored child of `parent`, including lifted views.
    fileprivate func isDirectAuthoredChild(_ view: NodeView, of parent: NodeView) -> Bool {
        guard view !== parent else { return false }
        if view.superview === parent.container || fixedOverlay.authoredParent(of: view) === parent
            || (parent.scrollportHolder != nil && view.superview === parent.scrollportHolder) { return true }
        let logical = authoredParent(of: view)
        return logical === parent || logical === parent.container
    }

    /// `parent`'s live direct children in authored order, including lifted children and flat leaves.
    fileprivate func authoredChildIDs(of parent: NodeView) -> [UInt32] {
        guard let ids = flats.children(of: parent.id) ?? (viewport as? Viewport)?.childLists[parent.id] else {
            return parent.stayingChildNodes.map(\.id)
        }
        return ids.filter { views[$0].map { isDirectAuthoredChild($0, of: parent) } ?? (flats.parent(of: $0) == parent.id) }
    }

    /// Whether moving existing `child` (view or flat box) out of its current parent touches a
    /// watched subtree, a watched row, or another list's watched prefix. Caches non-list
    /// ancestor dependence so moving many siblings walks their shared path once.
    private func detaches(_ child: UInt32, target parentID: UInt32, watch: RowWatch,
                          readsChildren: (NodeView) -> Bool, listReadsAll: (NodeView) -> Bool,
                          cache: inout [ObjectIdentifier: Bool], dependencies: ListRowDependencies) -> Bool {
        if watch.overflowed || watch.holders.contains(child) { return true }
        let start: NodeView, includeSelf: Bool, directChild: UInt32?
        if let view = views[child] {
            guard views[parentID].map({ isDirectAuthoredChild(view, of: $0) }) != true else { return false }
            start = view; includeSelf = false; directChild = child
        } else if flats.isFlat(child) {
            guard flats.parent(of: child) != parentID else { return false }
            guard let host = flats.host(of: child) else { return true }
            start = host; includeSelf = true; directChild = host.holdsRows ? host.id : nil
        } else { return false }
        var row: NodeView = start, detached = false, visited: [ObjectIdentifier] = []
        let ok = walkAuthoredAncestors(from: start, includeSelf: includeSelf) { n in
            #if DEBUG
            dependencies.detachWalkSteps += 1
            #endif
            if n.holdsRows {
                if listReadsAll(n) { detached = true; return false }
                let s = watch.state(of: n, presenter: self)
                detached = s.unindexed || s.rows.contains(row.id) || (directChild == row.id && n.id != parentID && s.prefixSet.contains(child))
                return false
            }
            let key = ObjectIdentifier(n)
            if let known = cache[key] { detached = known; return false }
            visited.append(key)
            if readsChildren(n) { detached = true; return false }
            row = n
            return true
        }
        let result = detached || !ok
        if ok { for key in visited { cache[key] = result } }
        return result
    }

    /// Unlike the navigation shortcut, page passes need an unchanged list
    /// port and no page scroller inside its rows. A row's overflow ends at that port.
    func onlyRowFill(_ batch: Batch) -> Bool {
        guard !applying, !pageGeometryOwed, pendingScrolls.isEmpty, !navigation.syncOwed, let dependencies = listRowDependencies,
              dependencies.scrollers == pageScrollers, !dependencies.nestedScrollers else { return false }
        /// Whether `id` is in the rows of a virtualized list with a scroll view: its rows' owner, or, past any
        /// consecutive sideways swipe rows, which hold a row's body and no rows of their own, that list
        /// (`classifyListRows` caches each owner link).
        func inListRows(_ id: UInt32) -> Bool {
            guard var owner = dependencies.locs[id]?.owner else { return false }
            var depth = 0
            while !collections.owns(owner), views[owner]?.sidewaysSwipeRow == true {
                guard depth < Self.maxRowOwnerDepth, let next = dependencies.locs[owner]?.owner, next != owner else { return false }
                owner = next
                depth += 1
            }
            return collections.owns(owner) && views[owner]?.scroll != nil
        }
        if batch.controls || batch.controlReads?.isEmpty == false {
            guard let reads = batch.controlReads, reads.keys.allSatisfy(inListRows) else { return false }
        }
        for i in batch.ops.indices {
            let kind = batch.ops[i].op
            if kind == .collections { continue }
            let id = batch.ops[i].id
            if kind == .children, batch.ops[i].ids.contains(where: { child in
                if let v = views[child] { return views[id].map { !isDirectAuthoredChild(v, of: $0) } ?? true }
                return flats.isFlat(child) && flats.parent(of: child) != id
            }) { return false }
            if collections.owns(id) {
                guard views[id]?.scroll != nil && (kind == .content || kind == .children) else { return false }
                continue
            }
            if kind != .create, case .viewless? = dependencies.locs[id] { continue }
            guard inListRows(id) else { return false }
            // A batch restores scroll positions only if it began as no row fill (`finishScrollPositions`), and a
            // `scrollFollowEnd` written here makes a swipe row a page scroller that the restore brings to its end
            if kind == .create || kind == .props, batch.ops[i].props["scrollFollowEnd"] != nil || batch.ops[i].clear.contains("scrollFollowEnd") {
                return false
            }
            if kind == .create || kind == .style {
                let made = batch.ops[i].kind
                let oy = batch.ops[i].style["overflow_y"]?.string
                let swipe = kind == .create ? batch.ops[i].props["swipeContent"] != nil : views[id]?.swipeOwner == true
                if made == "list" || (batch.ops[i].makesScroller(restyled: views[id]) && !NodeView.sidewaysSwipeRow(swipe: swipe, overflowY: oy)) {
                    return false
                }
                // Hiding a live sideways swipe row (or an ancestor of it) must capture its position before its box goes.
                if kind == .style, batch.ops[i].style["display"]?.string == "none", let target = views[id],
                   scrollers.contains(where: { views[$0].map { $0.sidewaysSwipeRow && $0.isDescendant(of: target) } == true }) {
                    return false
                }
            }
        }
        return true
    }

    func onlyListRows(_ batch: Batch) -> Bool { classifyListRows(batch).rowsOnly }

    /// Whether `batch` may skip the projection and segment passes (`rowsOnly`) and, apart from
    /// that, `MenuHost.sync` (`skipsMenus`): one per-node rule over what each reads (expo/exact#2895,
    /// #3287, #3290). The projection reads a list's rows only where they hold what it watches, a
    /// route's content only down to its own children and what it watches (`stepsBelowRoute`), and
    /// not a key's echo into a bar's search field, which the bar takes itself (`echoesBarSearch`).
    /// Read before the batch applies, while its destroys still have views. A batch that changes no
    /// node is each pass's own to judge, and its `rowsOnly` speaks for the projection alone.
    func classifyListRows(_ batch: Batch) -> (rowsOnly: Bool, skipsMenus: Bool) {
        let controlsOK = !batch.controls || batch.controlReads != nil
        var nav = batch.rootTabs == nil && batch.segmentGroups == nil && !batch.splitChanged && controlsOK
        // What `MenuHost.prepareBatch` counts as a change besides ops and control reads.
        var menu = batch.changesNodes && !batch.replacesTree && !batch.splitChanged && !batch.facts
            && batch.rides.isEmpty && batch.rootTabs == nil && batch.routeInspectors == nil && controlsOK
        guard batch.changesNodes else { return (nav, false) }
        guard nav || menu else { return (false, false) }
        func isPerNodeTermsOp(_ name: String?) -> Bool {
            switch name {
            case "scrollTerms", "reach", "holderReach", "ownerCleared", "ownerWrites", "nativeTerms": true
            default: false
            }
        }
        if batch.controlReads?.isEmpty ?? true, batch.ops.allSatisfy({ op in
            op.op == .unknown && isPerNodeTermsOp(op.payload["op"] as? String)
        }) {
            return (nav, menu)
        }
        let dependencies = listRowDependencies ?? ListRowDependencies(self, routeTargets: Set(
            navigation.routeSurfaces.values.flatMap { route in
                let props = route.node.props
                return [props["navigationScroll"], props["navigationPresentation"] == "popover" ? props["navigationPopoverAnchor"] : nil]
            }.compactMap { $0 }.filter { !$0.isEmpty }))
        listRowDependencies = dependencies
        let back = dependencies.back, byID = dependencies.byID, readNamed = dependencies.readNamed
        let readWatch = dependencies.readWatch, searched = dependencies.searched
        func menuDependencies() -> ListRowDependencies.MenuDependencies { dependencies.menus(in: self) }
        func projected(_ props: [String: String], includingID: Bool = true) -> Bool {
            ListRowDependencies.readsInside(props, back: back, named: readNamed) || props["accessibilityRole"] == "tabpanel"
                || props["navigationKey"] != nil || props["navigationBack"] != nil
                || (includingID && props["id"].map(byID.contains) == true)
        }
        let readsInside: (NodeView) -> Bool = { ListRowDependencies.readsInside($0.props, back: back, named: readNamed) }
        func isRowPort(_ list: NodeView) -> Bool { list.kind == "scroll" || (list.kind == "list" && collections.owns(list.id)) }
        var placed: [UInt32: UInt32] = [:], created = Set<UInt32>(), createdProjected = Set<UInt32>()
        for i in batch.ops.indices {
            let kind = batch.ops[i].op, id = batch.ops[i].id
            if kind == .children {
                for child in batch.ops[i].ids {
                    if flats.isFlat(child), flats.parent(of: child) != id { dependencies.forget(child, flats: flats) }
                    placed[child] = id
                }
            } else if kind == .layoutPromote, let parent = batch.ops[i].layoutParent {
                dependencies.forget(id, flats: flats); placed[id] = parent
            } else if kind == .create {
                dependencies.forget(id, flats: flats); created.insert(id)
                if projected(batch.ops[i].props) { createdProjected.insert(id) } else { createdProjected.remove(id) }
                if menu, ListRowDependencies.setsStaticMenuProps(batch.ops[i].props) { menu = false }
            } else if menu, kind == .props, ListRowDependencies.setsStaticMenuProps(batch.ops[i].props) {
                menu = false
            } else if menu, kind == .paragraph, batch.ops[i].runs.contains(where: { $0.props["contextPopover"]?.isEmpty == false || $0.props["href"].map(NodeView.hasLinkMenu) == true }) {
                menu = false
            }
        }
        /// Not a route or the routes' owner, and not inside what the projection reads whole
        /// or a bar-hosted readout (`barHosts`).
        func rowsList(_ list: NodeView) -> Bool {
            guard isRowPort(list) else { return false }
            if let known = dependencies.lists[ObjectIdentifier(list)] { return known }
            let ok = !projected(list.props, includingID: false) && navigation.container !== list
                && !navigation.barHosts(list)
                && !anyAuthoredAncestor(from: list, readsInside)
            dependencies.lists[ObjectIdentifier(list)] = ok
            return ok
        }
        func rowLoc(_ id: UInt32, _ depth: Int = 0) -> ListRowDependencies.RowLoc {
            if let known = dependencies.locs[id] { return known }
            var loc = ListRowDependencies.RowLoc.outside, visited: [(UInt32, Bool)] = [], baseProj = false
            if let view = views[id] {
                var row: NodeView?, hitProj = false
                let ok = walkAuthoredAncestors(from: view, includeSelf: true) { n in
                    if n !== view {
                        if n.holdsRows {
                            if let row { loc = .inList(owner: n.id, row: row.id, projected: hitProj) }
                            return false
                        }
                        if let known = dependencies.locs[n.id] {
                            if case .inList(let o, let r, let p) = known {
                                loc = .inList(owner: o, row: r, projected: hitProj || p); baseProj = p
                            }
                            return false
                        }
                    }
                    let selfProj = projected(n.props)
                    if n !== view, views[n.id] === n { visited.append((n.id, selfProj)) }
                    if selfProj { hitProj = true }
                    row = n
                    return true
                }
                if !ok { loc = .outside; visited.removeAll() }
            } else if depth < Self.maxRowOwnerDepth, let parent = placed[id] ?? flats.parent(of: id) {
                let selfProj = createdProjected.contains(id)
                if let list = views[parent], list.holdsRows {
                    loc = .inList(owner: parent, row: id, projected: selfProj)
                } else if case .inList(let o, let r, let p) = rowLoc(parent, depth + 1) {
                    loc = .inList(owner: o, row: r, projected: selfProj || p)
                }
            } else if !created.contains(id), !flats.isFlat(id), leaving[id] == nil {
                loc = .viewless
            }
            if case .inList(let o, let r, _) = loc {
                var above = baseProj
                for (mid, selfProj) in visited.reversed() {
                    above = above || selfProj
                    dependencies.locs[mid] = .inList(owner: o, row: r, projected: above)
                }
                // A sideways swipe row's own owner, which a row fill reads past it (`onlyRowFill`).
                if depth < Self.maxRowOwnerDepth, views[o]?.sidewaysSwipeRow == true { _ = rowLoc(o, depth + 1) }
            } else { for (mid, _) in visited { dependencies.locs[mid] = .outside } }
            dependencies.locs[id] = loc
            return loc
        }
        // Each walked node's steps below its route (`stepsBelowRoute`), and whether each route reached is read whole,
        // shared by the batch's ops.
        var routeSteps: [UInt32: Int] = [:], routesReadWhole: [UInt32: Bool] = [:]
        /// `route`'s own steps: 0, or nil where the projection reads all it holds: for the container, which carries the
        /// selected key too, for a route not yet projected, which has no surface, and for a route that is, or sits
        /// inside, a node read whole, such as one a bar item's label names (`readsInside`).
        func stepsOf(route: NodeView) -> Int? {
            guard navigation.routeSurfaces[route.id]?.node === route else { return nil }
            if let known = routesReadWhole[route.id] { return known ? nil : 0 }
            let whole = anyAuthoredAncestor(from: route, includeSelf: true, readsInside)
            routesReadWhole[route.id] = whole
            return whole ? nil : 0
        }
        /// How far `view` is below its route: 1 for the route's own child, 2 for a grandchild, and so on. The
        /// projection reads each of a route's own children for what it is (the header, a toolbar, a search's filter
        /// or results, a split's placeholder, a scroller): its props and style, and whether it is there. 0 where the
        /// projection may read `view` itself: it is a route, outside every route, or at or under a node read whole.
        /// A node found by its id is read for what it is, not whole: it and its ancestors are watched (`readWatch`).
        func stepsBelowRoute(_ view: NodeView) -> Int {
            var path: [UInt32] = [], above: Int?
            let ok = walkAuthoredAncestors(from: view, includeSelf: true) { n in
                if let known = routeSteps[n.id] { above = known > 0 ? known : nil; return false }
                if n !== view, n.props["navigationKey"] != nil { above = stepsOf(route: n); return false }
                if projected(n.props, includingID: false) || n === navigation.container { return false }
                path.append(n.id)
                // UIKit holds a paired search's results, and an expanded split's placeholder, out of their route.
                if let route = navigation.searchResultsParent(of: n) ?? navigation.splitPlaceholderParent(of: n) {
                    above = stepsOf(route: route)
                    return false
                }
                return true
            }
            for (i, id) in path.enumerated() { routeSteps[id] = ok ? above.map { $0 + path.count - i } ?? 0 : 0 }
            return routeSteps[view.id] ?? 0
        }
        /// Whether the projection reads nothing an op on `id` changes: `id` holds nothing the projection watches and
        /// is below its route's own children (`stepsBelowRoute`), or is one of them and the op leaves what it is
        /// (`reshapes` false). An op that only places `id`'s children (`placesChildren`) leaves what a watched `id`
        /// is too; its caller judges the children it places as a list's rows (`RowWatch.acceptsListOp`). A node this
        /// batch makes, or a flat leaf, is judged where its parent places it.
        func unreadBelowRoute(_ id: UInt32, reshapes: Bool, placesChildren: Bool) -> Bool {
            assert(!reshapes || !placesChildren, "placing children leaves what a node is")
            // Past the walk's limit `holders` misses some ancestors of a watched node.
            guard !readWatch.overflowed else { return false }
            var at = id, placedDepth = 0
            while views[at] == nil {
                guard placedDepth < Self.maxRowOwnerDepth, !createdProjected.contains(at),
                      let parent = placed[at] ?? flats.parent(of: at) else { return false }
                at = parent
                placedDepth += 1
            }
            guard let view = views[at] else { return false }
            if placedDepth == 0, readWatch.holders.contains(at), !placesChildren { return false }
            let steps = stepsBelowRoute(view)
            return steps > 0 && steps + placedDepth >= (reshapes ? 2 : 1)
        }
        /// `reshapes`: the op can change what its node is, its props or style, or whether it is there.
        /// `placesChildren`: it only places the node's children (`unreadBelowRoute`).
        func plain(_ id: UInt32, menu: Bool = false, rejectPrefix: Bool = false, reshapes: Bool = true,
                   placesChildren: Bool = false) -> Bool {
            switch rowLoc(id) {
            case .outside: return !menu && unreadBelowRoute(id, reshapes: reshapes, placesChildren: placesChildren)
            case .viewless: return true
            case .inList(let owner, let row, let proj):
                guard let list = views[owner] else { return false }
                guard !menu else {
                    guard isRowPort(list) else { return false }
                    let menuReads = menuDependencies()
                    if !menuReads.hasMenus { return true }
                    if menuReads.menuWatch.holders.contains(id) || menuReads.listReadsAllMenus(list, presenter: self) { return false }
                    let s = menuReads.menuWatch.state(of: list, presenter: self)
                    return !s.unindexed && !s.rows.contains(row) && (!rejectPrefix || !s.prefixSet.contains(id))
                }
                let s = readWatch.state(of: list, presenter: self)
                // A row destroyed or lifted ahead of the list's last watched row shifts the watched rows, which
                // `RowWatch` holds by position.
                if rejectPrefix, s.unindexed || s.prefixSet.contains(id) { return false }
                // The rows rule, else the rule for any node below its route: a watched row, or a list that is no
                // row port, still holds nodes the projection does not read.
                return (!proj && rowsList(list) && !s.unindexed && !s.rows.contains(row))
                    || unreadBelowRoute(id, reshapes: reshapes, placesChildren: placesChildren)
            }
        }
        func inSearchedRows(_ id: UInt32, extraDepth: Int = 0) -> Bool {
            guard !searched.isEmpty else { return false }
            var cur = id, depth = extraDepth
            while views[cur] == nil, depth < Presenter.contentScrollerMaxDepth,
                  let parent = placed[cur] ?? flats.parent(of: cur) {
                cur = parent; depth += 1
            }
            guard let start = views[cur] else { return false }
            return reachesSearched(from: start, includeSelf: true, initialDepth: depth, searched: searched)
        }
        var readDetachCache: [ObjectIdentifier: Bool] = [:], menuDetachCache: [ObjectIdentifier: Bool] = [:]
        func acceptsReadChild(_ child: UInt32, into parentID: UInt32) -> Bool {
            if readWatch.holders.contains(child) || createdProjected.contains(child) { return false }
            if let view = views[child], views[parentID].map({ isDirectAuthoredChild(view, of: $0) }) != true {
                if projected(view.props) || inSearchedRows(parentID, extraDepth: 1) { return false }
            }
            return !detaches(child, target: parentID, watch: readWatch,
                             readsChildren: { projected($0.props) || $0 === navigation.container },
                             listReadsAll: { !rowsList($0) }, cache: &readDetachCache, dependencies: dependencies)
        }
        func acceptsMenuChild(_ child: UInt32, into parentID: UInt32) -> Bool {
            let menuReads = menuDependencies()
            return !menuReads.hasMenus || !detaches(child, target: parentID, watch: menuReads.menuWatch, readsChildren: { menuReads.menuNodes.contains($0.id) },
                                             listReadsAll: { menuReads.listReadsAllMenus($0, presenter: self) }, cache: &menuDetachCache, dependencies: dependencies)
        }
        /// Whether `op` only echoes a key into a bar's search field (`HeaderSearch`), which the projection otherwise
        /// reads whole with its header: it writes the field's `value` alone, which the bar takes itself once the batch
        /// is applied (`BarSearch.valueWritten`), or the authored field's box, which no bar reads. The bar reads the
        /// field's other props and its style. A label or a bar item that names the field reads neither its value nor
        /// its box (`referencedLabel`, `HeaderShape.Item`). A node found by its id (`byID`) is read for what it is, its
        /// box included, as a popover anchored to the field reads it.
        func echoesBarSearch(_ op: borrowing BatchOp) -> Bool {
            #if os(iOS)
            guard let field = views[op.id], field.headerSearch != nil else { return false }
            var unnamed = field.props
            unnamed["id"] = nil
            guard !projected(unnamed) else { return false }
            if op.writesOnly("value") { return true }
            return (op.op == .frame || op.op == .fieldContent) && field.props["id"].map(byID.contains) != true
            #else
            return false
            #endif
        }
        // A control read may name a node no op does (`Batch.takeControls` reads every radio).
        if let reads = batch.controlReads, !reads.isEmpty {
            if nav { nav = reads.keys.allSatisfy { plain($0, reshapes: false) } }
            if menu { menu = reads.keys.allSatisfy { plain($0, menu: true) } }
            if !nav && !menu { return (false, false) }
        }
        // Takes and returns the flags rather than assigning captured ones: a nested function that
        // assigns a captured variable and borrows its argument crashes Swift 6.4.2 (MandatoryAllocBoxToStack).
        func classify(_ op: borrowing BatchOp, _ nav: Bool, _ menu: Bool) -> (Bool, Bool) {
            // The menus judge the echo as any op on the field (`plain`).
            if nav, echoesBarSearch(op) { return (true, menu && plain(op.id, menu: true)) }
            var nav = nav, menu = menu
            let id = op.id
            if nav, !readNamed.isEmpty, op.op == .paragraph || op.op == .destroy {
                let runs = op.runs + (views[id]?.inlineText ?? []) + [inlineText(id)].compactMap { $0 }
                if runs.contains(where: { $0.props["id"].map(readNamed.contains) == true }) { nav = false }
            }
            switch op.op {
            case .collections: break
            case .children, .content, .frame, .rank, .fieldContent:
                let list = views[id].flatMap { $0.holdsRows ? $0 : nil }
                // A sideways swipe row is also in its list's rows; record its owner for `onlyRowFill`.
                if let list, list.sidewaysSwipeRow { _ = rowLoc(list.id) }
                if nav {
                    // A list that is no row port has no rows of its own to judge, and is judged as any node.
                    if let list, isRowPort(list) {
                        nav = (op.op == .children || op.op == .content || !projected(list.props)) && rowsList(list)
                            && readWatch.acceptsListOp(list, op, presenter: self,
                                acceptsPrefix: { !createdProjected.contains($0) }, acceptsTail: { acceptsReadChild($0, into: id) })
                    } else if op.op != .children {
                        nav = plain(id, reshapes: false)
                    } else if let view = views[id] {
                        nav = plain(id, reshapes: false, placesChildren: true)
                            && readWatch.acceptsListOp(view, op, presenter: self, acceptsTail: { acceptsReadChild($0, into: id) })
                    } else {
                        nav = plain(id, reshapes: false, placesChildren: true) && op.ids.allSatisfy { acceptsReadChild($0, into: id) }
                    }
                }
                if menu {
                    if let list {
                        let menuReads = menuDependencies()
                        menu = isRowPort(list) && (!menuReads.hasMenus || (!menuReads.listReadsAllMenus(list, presenter: self)
                            && menuReads.menuWatch.acceptsListOp(list, op, presenter: self, acceptsTail: { acceptsMenuChild($0, into: id) })))
                    } else {
                        menu = plain(id, menu: true) && (op.op != .children || !menuDependencies().hasMenus || op.ids.allSatisfy { acceptsMenuChild($0, into: id) })
                    }
                }
            case .create, .props:
                let prefixMove = op.op == .props && (op.props["fixedHost"] != nil || op.clear.contains("fixedHost"))
                if nav {
                    var props = op.op == .props ? views[id]?.props ?? [:] : [:]
                    for key in op.clear { props.removeValue(forKey: key) }
                    props.merge(op.props) { _, new in new }
                    nav = !projected(props) && plain(id, rejectPrefix: prefixMove, reshapes: !op.writesOnly("text", "value"))
                        && !(op.makesVerticalScroller(restyled: views[id]) && inSearchedRows(id))
                }
                if menu { menu = plain(id, menu: true, rejectPrefix: prefixMove) && !ListRowDependencies.setsMenuProps(op.props, invoked: menuDependencies().allInvoked) }
            case .present:
                // A fade inside a bar-hosted readout is handled directly by `barHosted.faded` (`NavigationTitleIOS.swift`).
                if nav {
                    nav = views[id].map { v in
                        (op.property == "opacity" && navigation.barHosts(v))
                            || !anyAuthoredAncestor(from: v, includeSelf: true, readsInside)
                    } ?? plain(id, reshapes: false)
                }
                if menu, flats.isFlat(id), op.property != "opacity" { menu = plain(id, menu: true) }
            case .layoutPromote:
                if nav { nav = plain(id) && (op.layoutChildren?.allSatisfy { acceptsReadChild($0.id, into: id) } ?? true) }
                if menu { menu = plain(id, menu: true) && (!menuDependencies().hasMenus || (op.layoutChildren?.allSatisfy { acceptsMenuChild($0.id, into: id) } ?? true)) }
            case .style:
                if nav { nav = plain(id) && !(op.makesVerticalScroller(restyled: views[id]) && inSearchedRows(id)) }
                if menu { menu = plain(id, menu: true) }
            case .paragraph:
                if nav { nav = plain(id, reshapes: false) }
                if menu {
                    let invoked = menuDependencies().allInvoked
                    menu = plain(id, menu: true) && !op.runs.contains {
                        $0.props["contextPopover"]?.isEmpty == false || $0.props["href"].map(NodeView.hasLinkMenu) == true
                            || $0.props["id"].map(invoked.contains) == true
                    }
                }
            case .destroy, .flow, .animations, .layoutHits, .layoutHitsWithdrawn, .svg, .canvas2d, .surface, .surfaceWork, .table, .fragments:
                let rejectPrefix = op.op == .destroy
                if nav { nav = plain(id, rejectPrefix: rejectPrefix, reshapes: op.op == .destroy) }
                if menu { menu = plain(id, menu: true, rejectPrefix: rejectPrefix) }
            case .unknown:
                // Navigation and segments read `edgeScrollers`, `block`, `rootOffset`, `scrollportBars`,
                // and `barEdgeEffects`, never per-node reach or inset terms; menus read none of the
                // per-node owner/reach/terms ops (`OwnerBlocks.applied`).
                let name = op.payload["op"] as? String
                if isPerNodeTermsOp(name) {
                    break
                } else if name == "block" || name == "rootOffset" || name == "edgeScrollers" {
                    nav = false
                } else {
                    nav = false; menu = false
                }
            // Each op kind is named so a new one does not compile until placed.
            case .roots, .renew, .roles, .command, .hold, .region, .router, .title, .language,
                 .activity, .auth, .presence, .shareAck, .heightDrag, .transformDrag, .retireMotion,
                 .reorder, .exit, .flight, .land, .sticky, .sound, .midi:
                nav = false; menu = false
            }
            return (nav, menu)
        }
        for i in batch.ops.indices {
            (nav, menu) = classify(batch.ops[i], nav, menu)
            if !nav && !menu { return (false, false) }
        }
        return (nav, menu)
    }
}
#endif
