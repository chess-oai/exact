// @ref LLP 1127 D2, D5 — the navigation host's side of a split
// (SplitIOS.swift): when a stack splits, installing and writing its columns,
// following UIKit's changes to them, and which of its routes are live.
#if os(iOS) || os(tvOS)
import UIKit
import ExactKit

extension NavigationHost {
    /// The runner's rule for the stack whose first route is `root`
    /// (`Runtime.stackSplit`), where the device admits its split (`admitted`): nil for a
    /// stack that pushes, under the agent's own chrome too; `.none` while the runner is busy and cannot answer. It is
    /// the answer the last applied batch that could change it carried
    /// (`Batch.split`), so main does not wait on the owner for it, as at a
    /// transition's end while a reply's pump builds a page (LLP 1072 T2). A
    /// stack no batch has answered for yet (one being installed, a new root
    /// route, another list retained) is asked of the runner, and the batches
    /// after answer for it.
    func splitRule(_ root: RouteController?) -> StackSplit?? {
        // tvOS takes the split once a hand-built one is measured with the focus engine (LLP 1127 §4).
        #if os(tvOS)
        return .some(nil)
        #else
        guard !ExactEnv.authoredChrome, let root, let session = presenter.session else { return .some(nil) }
        // The tab or window can have a custom primary. An explicit split
        // still uses the runner's row associations when it finds a list.
        let requested = tabWantsSplit(root) ? StackSplit(asked: true, list: nil, width: Self.tabSplitWidth(root.node.props["navigationSplit"]), rows: [:]) : nil
        let retained = split?.list.stackRoutes.first === root ? split?.listNode ?? 0 : 0
        let results = candidateSearchResult(in: root)?.id ?? 0
        if let heard = heardSplit, heard.read.view == root.node.id, heard.read.retained == retained, heard.read.results == results { return .some(Self.admitted(heard.rule) ?? requested) }
        guard let read = session.runtime.on(busy: nil, { session.runtime.readSplit(root.node.id, retained: retained, results: results, sequence: session.runtime.sequence.newest) }) else { return nil }
        heardSplit = HeardSplit(read)
        return .some(Self.admitted(heardSplit?.rule) ?? requested)
        #endif
    }

    /// The runner's rule where the device admits its split, for a stack outside a tab: an iPad's splits where the
    /// root route asks, or the rule finds a list whose rows push and that is not written as a grid of columns
    /// (LLP 1127 D19); any other device's only where the route asks, since UIKit builds no split an app did not
    /// make (D1, D13).
    static func admitted(_ rule: StackSplit?, idiom: UIUserInterfaceIdiom = UIDevice.current.userInterfaceIdiom) -> StackSplit? {
        rule?.asked == true || (idiom == .pad && rule?.grid == false) ? rule : nil
    }

    #if os(iOS)
    /// A batch's split rule (`Batch.split`), as it prepares: the newest the
    /// runtime made is the one main keeps.
    func hearSplit(_ batch: Batch) {
        guard let read = batch.split, read.sequence > heardSplit?.read.sequence ?? 0 else { return }
        heardSplit = heardSplit?.read.json == read.json ? heardSplit.map { HeardSplit(read, rule: $0.rule) } : HeardSplit(read)
    }
    #endif

    var columnsLayoutHeld: Bool { split?.movesColumns == true || tabSplits.values.contains { $0.movesColumns } }

    /// Whether `nav` is a column of a split UIKit is moving, which lays its bars out itself.
    func columnLayoutHeld(_ nav: UINavigationController) -> Bool {
        if let split, split.holds(nav), split.laysOutItself { return true }
        return tabSplits.values.contains { $0.holds(nav) && $0.laysOutItself }
    }

    /// Whether the stack whose first route is `root` splits; nil while the runner is busy.
    func splits(_ root: RouteController?) -> Bool? { splitRule(root).map { $0 != nil } }

    /// The split's columns (two for `.doubleColumn`, three for `.tripleColumn`), each a
    /// navigation controller of its own (`makeNavigation`, so the `navigation` hatch receives
    /// each), as the primary owner, holding the first routes before its view enters the
    /// window, where UIKit collapses or expands it.
    func makeSplit(first: [RouteController], rule: StackSplit) -> SplitIOS {
        let list = makeNavigation(first: first.first?.node)
        let supplementary = rule.triple ? makeNavigation(first: nil) : nil
        let detail = makeNavigation(first: nil)
        let split = SplitIOS(list: list, supplementary: supplementary, detail: detail) { [weak self, weak presenter = livePresenter] routes, nav, animated in
            guard let self, presenter != nil else { return false }
            return writeStack(routes, in: nav, animated: animated, visible: true)
        }
        split.listNode = rule.list
        split.rule = rule
        split.empty.host = self
        split.keepsOnPop = { [weak self, weak presenter = livePresenter, weak split] in
            guard let self, presenter != nil, let split else { return true }
            return popOnlyShowsList(split)
        }
        split.keepsOnSupplementaryPop = { [weak self, weak presenter = livePresenter, weak split] in
            guard let self, presenter != nil, let split else { return true }
            return popOnlyShowsPrimary(split)
        }
        split.changed = { [weak self, weak presenter = livePresenter, weak split] in
            guard let self, presenter != nil, let split else { return }
            // What UIKit's move shows is projected by the pass after it
            if split.adapting { return requestSplitReconcile() }
            if self.split === split {
                splitChanged()
            } else {
                syncSplitPlaceholder(split)
                paintSidebar(split)
                if !runHeldSync(), !syncing, !resyncOwed, !splitsAdapting, !splitRecordsPending, !splitRest.owed {
                    syncSplitBack(split)
                }
            }
        }
        split.readPops = { [weak self, weak presenter = livePresenter] in
            guard let self, presenter != nil else { return }
            recordPops()
        }
        split.mayRest = { [weak self, weak presenter = livePresenter] in
            guard let self, presenter != nil else { return }
            splitMayRest()
        }
        split.inspectorClosed = { [weak self, weak presenter = livePresenter, weak split] in
            guard let self, presenter != nil, let split, self.split === split,
                  split.inspecting?.key == selectedKey else { return }
            goBack()
        }
        split.columnsMove = { [weak self, weak presenter = livePresenter, weak split] in
            guard let self, let presenter, let split, self.split === split else { return }
            coversChanged()
            presenter.owners.publish()
        }
        split.columnsWillChange = { [weak self, weak presenter = livePresenter] in
            guard let self, let presenter else { return }
            var focused = presenter.focusedNode
            #if os(iOS)
            // Leave the search field's editing to its controller because restoring focus here can reopen a dismissed search
            if focused?.headerSearch != nil { focused = nil }
            #endif
            focusAcrossColumns = focused
        }
        split.columnsDidChange = { [weak self, weak presenter = livePresenter] in
            guard let self, let presenter, let node = focusAcrossColumns else { return }
            focusAcrossColumns = nil
            guard presenter.views[node.id] === node, presenter.focusedNode !== node,
                  !isInactiveRoute(containing: node) else { return }
            presenter.focusNode(node)
        }
        #if os(iOS)
        if let root = first.first { split.setSearchOwner(root, children: searchChildIDs(of: root.node)) }
        split.stageForExpansion = { [weak self, weak presenter = livePresenter, weak split] in
            guard let self, presenter != nil, let split, self.split === split else { return }
            split.stageExpansion(committedSplitRoutes, awaitingCommit: split.searchState.pop != nil)
        }
        #endif
        split.listWillBeCovered = { [weak split] in
            (split?.list.stackRoutes.first as? RouteController)?.search?.resign()
        }
        split.willPush = { [weak self, weak presenter = livePresenter] route, beneath in
            guard let self, presenter != nil else { return }
            prepareRoutePush(route, beneath: beneath)
        }
        split.baseChanged = { [weak self, weak presenter = livePresenter, weak split] base in
            guard let self, presenter != nil, let split else { return }
            self.prepareColumnTransition(base, in: split)
        }
        return split
    }

    private func prepareSplitColumns(_ wanted: [RouteController], in columns: SplitIOS, forTab: Bool = false) -> [RouteController]? {
        let gen = tabHandoff.generation
        let initialSupp = columns.supplementaryRoutes
        let initialDetail = columns.detail.stackRoutes.compactMap { $0 as? RouteController }
        let cols = columns.partition(wanted)
        let wantedList = cols.root.map { [$0] } ?? []
        let wantedSupp = cols.middle.map { [$0] } ?? []
        let wantedDetail = cols.detail
        let firstAfterRoot = cols.middle ?? wantedDetail.first
        var finalList = prepareRoutes(wantedList, in: columns.list, splitDetail: .incoming(firstAfterRoot), replacesRoutes: true)
        if forTab, tabHandoff.generation != gen { return nil }
        guard columns.columnNavigations.allSatisfy({ stacks[ObjectIdentifier($0)] != nil }) else { return nil }
        var finalSupp: [RouteController] = []
        if let supplementary = columns.supplementary {
            let liveSuppAfterList = supplementary.stackRoutes.compactMap { $0 as? RouteController }
            let suppForPrepare = !liveSuppAfterList.elementsEqual(initialSupp, by: ===) ? liveSuppAfterList : wantedSupp
            finalSupp = prepareRoutes(suppForPrepare, in: supplementary, splitDetail: .incoming(wantedDetail.first),
                                      splitListRoot: finalList.first, replacesRoutes: true)
            if forTab, tabHandoff.generation != gen { return nil }
            guard columns.columnNavigations.allSatisfy({ stacks[ObjectIdentifier($0)] != nil }) else { return nil }
        }
        let liveDetailAfterList = columns.detail.stackRoutes.compactMap { $0 as? RouteController }
        let detailForPrepare = !liveDetailAfterList.elementsEqual(initialDetail, by: ===) ? liveDetailAfterList : wantedDetail
        let listBeforeDetail = columns.list.stackRoutes.compactMap { $0 as? RouteController }
        let finalDetail = prepareRoutes(detailForPrepare, in: columns.detail, splitListRoot: finalList.first, replacesRoutes: true)
        if forTab, tabHandoff.generation != gen { return nil }
        guard columns.columnNavigations.allSatisfy({ stacks[ObjectIdentifier($0)] != nil }) else { return nil }
        let liveListAfterDetail = columns.list.stackRoutes.compactMap { $0 as? RouteController }
        if !liveListAfterDetail.elementsEqual(listBeforeDetail, by: ===) {
            finalList = liveListAfterDetail
        }
        guard let listRoot = finalList.first else {
            return wanted.isEmpty && finalSupp.isEmpty && finalDetail.isEmpty ? [] : nil
        }
        return [listRoot] + finalSupp + finalDetail
    }

    func startSplit(_ split: SplitIOS, first: [RouteController], forTab: Bool = false) {
        guard let finalFirst = prepareSplitColumns(first, in: split, forTab: forTab) else { return }
        // Pushed columns keep their bar, empty panes included (LLP 1127 D7)
        for nav in [split.supplementary, split.detail].compactMap({ $0 }) {
            let hidden = !barShows(nav)
            nav.setNavigationBarHidden(hidden, animated: false)
            stacks[ObjectIdentifier(nav)]?.hidBar = hidden
        }
        let cols = split.partition(finalFirst)
        split.applyControls(from: cols.root?.node, middle: cols.middle?.node)
        split.show(finalFirst, animated: false)
        syncSplitPlaceholder(split)
        syncSplitBack(split)
        for nav in split.columnNavigations { watchPops(nav) }
    }

    func installSplit(_ p: Projection, first: [RouteController], rule: StackSplit, in parent: UIViewController) {
        let split = makeSplit(first: first, rule: rule)
        split.launchTop = SplitIOS.launchTop(presenter.session, routes: first.count)
        self.split = split
        primaryNavigation = split.list
        startSplit(split, first: first)
        parent.addChild(split.controller)
        let mount = ownerMount(p.root)
        split.controller.view.frame = ownerFrame(split.controller, in: mount)
        split.controller.view.autoresizingMask = []
        mount.addSubview(split.controller.view)
        split.controller.view.setPaintForeground(aboveAuthored: false)
        fitOwner()
        split.controller.didMove(toParent: parent)
        presenter.session?.log("navigation: the stack is a split, its list in one column and its detail in the other (LLP 1127)")
    }

    /// The stack in the split's columns, its routes projected into each,
    /// while UIKit moves neither them nor the columns (`changing`). Returns
    /// whether a lifted header or a column move holds the projection.
    func syncSplit(_ split: SplitIOS, _ wanted: [RouteController], animated: Bool, reveal: Bool? = nil) -> Bool {
        guard let stack = prepareSplitColumns(wanted, in: split) else { return false }
        let priorSupp = split.supplementaryRoutes
        let priorDetail = split.detailRoutes
        let changingRoutes: Bool
        #if os(iOS)
        if split.pairedSearch?.placesResultsInDetail == true {
            changingRoutes = !split.matchesResultsProjection(stack) || split.searchOwner !== stack.first
        } else {
            changingRoutes = !split.held.elementsEqual(stack, by: ===)
        }
        #else
        changingRoutes = !split.held.elementsEqual(stack, by: ===)
        #endif
        // UIKit lays an arriving route out as it is given the stack: a lifted header must have left the layout by then
        if changingRoutes, liftHeld { return true }
        let cols = split.partition(stack)
        let topRoute = cols.detail.last ?? cols.middle
        let location = topRoute.flatMap { split.rule?.locations[$0.node.id] }
        let currentTop = split.detailRoutes.last ?? split.supplementaryRoutes.last
        let relocated = location != nil && split.topLocation != nil && location != split.topLocation && topRoute === currentTop
        // A row's press whose navigation the router took owes the detail a reveal, the same visit too: the row of the
        // detail kept behind the folded list shows it again (LLP 1127 D14)
        let revision = presenter.session?.routerRevision ?? 0
        let owed = reveal ?? (split.revealOwed && stack.count > 1 ? true : nil)
        if owed == true { split.launchTop = nil }
        guard split.show(stack, animated: animated, relocated: relocated, revealsDetail: owed) else {
            #if os(iOS)
            if split.pairedSearch?.placesResultsInDetail == true {
                scheduleSplitProjection()
                return true
            }
            #endif
            // A move that still holds the columns shows the router's stack in the pass after it (`reconcileSplits`)
            return split.adapting
        }
        let controlsChanged = split.applyControls(from: cols.root?.node, middle: cols.middle?.node)
        split.paintSidebar()
        syncSplitPlaceholder(split)
        syncSplitBack(split)
        split.topLocation = location
        split.syncedRevision = revision
        split.revealOwed = false
        if changingRoutes { lastTransition = "idle" }
        // A press that opened a route in a trailing column may hand its control's focus to its first autofocus
        if let arrived = split.detailRoutes.last, !priorDetail.contains(where: { $0 === arrived }) {
            presenter.pressShows(arrived.node)
        } else if let arrived = split.supplementaryRoutes.last, !priorSupp.contains(where: { $0 === arrived }) {
            presenter.pressShows(arrived.node)
        }
        // A sidebar's selected row follows the next column's base, a `replace` of its item included (LLP 1127 D3, D7)
        split.pressedRows = split.pressedRows.filter { id, _ in stack.contains { $0.node.id == id } }
        split.pressedSupplementaryRows = split.pressedSupplementaryRows.filter { id, _ in stack.contains { $0.node.id == id } }
        let row = detailRow(split, in: split.rule, base: stack.dropFirst().first)
        if !split.controller.isCollapsed, let list = split.listNode, row != split.sidebarRow {
            split.sidebarRow = row
            presenter.groupedLists?.sync(changed: [list])
        }
        if split.triple {
            let midRow = supplementarySelectedRow(split, in: split.rule, base: cols.detail.first)
            if !split.controller.isCollapsed, let midList = split.rule?.middleSplit?.list, midRow != split.supplementaryRow {
                split.supplementaryRow = midRow
                presenter.groupedLists?.sync(changed: [midList])
            } else if cols.middle == nil {
                split.supplementaryRow = nil
            }
        }
        // Slices published before a press's batch land ahead of it: only the presses' own batches end them
        if (!split.presses.isEmpty || !split.supplementaryPresses.isEmpty),
           split.presses.allSatisfy(\.landed), split.supplementaryPresses.allSatisfy(\.landed) {
            endPress(split, poll: false)
        }
        if !split.laysOutItself { ApplyProfile.time("nav.layout") { split.controller.view.layoutIfNeeded() } }
        if controlsChanged { presenter.owners.publish() }
        return false
    }

    /// An inactive tab keeps its columns and its row. Read its rule without replacing the active tab's subscription.
    func syncInactiveSplit(_ columns: SplitIOS, _ routes: [RouteController], sequence: UInt64) {
        columns.applyControls(from: routes.first?.node)
        let changed = !columns.held.elementsEqual(routes, by: ===)
        guard changed || !columns.presses.isEmpty else {
            #if os(iOS)
            reconcileBackHistory(in: columns.list)
            reconcileBackHistory(in: columns.detail)
            syncSplitBack(columns)
            #endif
            return
        }
        if let root = routes.first, let runtime = presenter.session?.runtime {
            #if os(iOS)
            let results = candidateSearchResult(in: root)?.id
            #else
            let results: UInt32? = nil // tvOS has no bar search
            #endif
            if let rule = runtime.stackSplitAnswer(root.node.id, retaining: columns.listNode, excluding: results) {
                columns.rule = rule
                columns.listNode = rule?.list
            } else {
                askSplitNextTurn()
            }
        } else if routes.isEmpty {
            columns.rule = nil
            columns.listNode = nil
        }
        creditPresses(columns, batch: sequence, stack: routes.map(\.node))
        if changed && (columns.inTransition || routesInFlight(routes)) {
            tabsHeld = true
            for owner in [columns.controller, columns.list, columns.detail] {
                if let transition = owner.transitionCoordinator { runHeld(after: transition) }
            }
            return
        }
        guard let finalRoutes = prepareSplitColumns(routes, in: columns) else { return }
        guard columns.show(finalRoutes, animated: false) else { tabsHeld = true; return }
        columns.paintSidebar()
        syncSplitPlaceholder(columns)
        syncSplitBack(columns)
        columns.pressedRows = columns.pressedRows.filter { id, _ in finalRoutes.contains { $0.node.id == id } }
        columns.sidebarRow = detailRow(columns, in: columns.rule, base: finalRoutes.dropFirst().first)
        if let list = columns.listNode { presenter.groupedLists?.sync(changed: [list]) }
    }

    /// A route pushed within N1 zooms from its `navigationSource` in the
    /// route beneath (ZoomPushIOS), as a pushed stack's does.
    private func prepareRoutePush(_ route: RouteController, beneath: RouteController) {
        #if os(iOS)
        prepareZoomPush(route, beneath: beneath)
        #endif
    }

    /// N1's own transition, which N0's push and pop of N1 play, belongs to
    /// N1's base (LLP 1127 D6, "How the columns move"): the zoom from or
    /// into the list's route that the base's `navigationSource` names
    /// (ZoomPushIOS), as the base pushed onto a stack would have, and none
    /// for a base that names none or for no base. A route pushed within N1
    /// has its own.
    private func prepareColumnTransition(_ base: RouteController?, in split: SplitIOS) {
        #if os(iOS)
        guard #available(iOS 18.0, *) else { return }
        split.detail.preferredTransition = nil
        guard let base, let beneath = split.supplementaryRoutes.first ?? (split.list.stackRoutes.first as? RouteController) else { return }
        prepareZoomPush(base, beneath: beneath, on: split.detail)
        #endif
    }

    /// The route a split's column stands for in UIKit's push or pop: `.supplementary` and
    /// `.secondary` are pushed onto N0 and popped off it with the route on their top (LLP 1127 §1, item 2).
    func pushedRoute(_ controller: UIViewController) -> RouteController? {
        if let route = controller as? RouteController { return route }
        if controller === split?.detail { return split?.detailRoutes.last }
        if let supplementary = split?.supplementary, controller === supplementary { return split?.supplementaryRoutes.last }
        return nil
    }

    /// UIKit changed what the split shows: the bars, the routes' insets,
    /// which routes are live (`routesShown`) and a sync its move held follow.
    func splitChanged() {
        guard let split else { return }
        syncSplitPlaceholder(split)
        #if os(iOS)
        for nav in split.columnNavigations { reconcileBackHistory(in: nav) }
        if split.paired {
            presenter.groupedLists?.sync(changed: nil)
            paintSidebar(split)
            // Paired splits reconcile Back with the rest of the split in scheduleSplitProjection -> syncSplit.
            scheduleSplitProjection()
            return
        }
        #endif
        // Nested, the top pushed column's `showBar` sets both its own `isToolbarHidden`
        // (which UIKit reads for the collapsed toolbar) and the list column's bars.
        if !split.detailNested { showBar(split.detail, animated: false) }
        if let supplementary = split.supplementary, !split.supplementaryNested { showBar(supplementary, animated: false) }
        if split.detailNested && split.list.topViewController === split.detail {
            showBar(split.detail, animated: false)
        } else if let supplementary = split.supplementary, split.supplementaryNested && split.list.topViewController === supplementary {
            showBar(supplementary, animated: false)
        } else {
            showBar(split.list, animated: false)
        }
        coversChanged()
        presenter.owners.publish()
        // Beside the detail the list is UIKit's sidebar list, collapsed its authored style (LLP 1127 D7),
        // and its route paints UIKit's sidebar material as its ground or its own backdrop (LLP 1127 D3)
        presenter.groupedLists?.sync(changed: nil)
        if split.inspecting != nil || presenter.modalHost.routes.last?.node.props["navigationInspector"] == "true" {
            projectionHeld = true
        }
        paintSidebar(split)
        // Let a held sync or pending split-pop reconciliation reconcile Back, header family, and hatches
        // together in `syncSplit`; otherwise reconcile split Back directly for the posture change.
        if !runHeldSync(), !syncing, !resyncOwed, !splitsAdapting, !splitRecordsPending, !splitRest.owed, self.split === split {
            syncSplitBack(split)
        }
    }

    /// The selected visit the expanded split gave to its inspector.
    var inspectorKey: String? {
        guard let split, !split.controller.isCollapsed, let route = split.inspecting,
              route.key == selectedKey else { return nil }
        return route.key
    }

    /// The selected visit a pop of the detail carries away from the inspector's column with the route it was over
    /// (the inspector, LLP 1127 §7): the one the column shows, or the one it showed as the pop began, which UIKit's pop has taken
    /// out of the column by the time the pop is followed (`SplitIOS.carried`).
    var poppingInspectorKey: String? {
        inspectorKey ?? split?.carried.flatMap { $0 == selectedKey ? $0 : nil }
    }

    /// The sheet an expanded split can show in its inspector column.
    func inspectorRoute(_ parts: [Range<Int>], _ wanted: [RouteController]) -> RouteController? {
        guard let split, split.inspects, !split.controller.isCollapsed, parts.count == 2, parts[1].count == 1 else { return nil }
        let route = wanted[parts[1].lowerBound]
        guard route.node.props["navigationPresentation"] == "modal", route.node.props["navigationInspector"] == "true" else { return nil }
        return route
    }

    func placeInspector(_ route: RouteController?, animated: Bool = true) {
        guard let split else { return }
        let nav = route.map { split.inspector ?? makeNavigation(first: $0.node) }
        if let route, let nav {
            let finalInspector = prepareRoutes([route], in: nav, replacesRoutes: true)
            guard stacks[ObjectIdentifier(nav)] != nil else { return }
            let liveRoute = finalInspector.first
            split.inspect(liveRoute, in: liveRoute != nil ? nav : nil, animated: animated)
            return
        }
        split.inspect(route, in: nav, animated: animated)
    }

    /// Whether UIKit's pop recognizer of `nav` pops a route of the router's:
    /// that of the stack in front, and of a split's either column.
    func follows(_ nav: UINavigationController) -> Bool {
        nav === navigation || (modalNavigation == nil && split?.holds(nav) == true)
    }

    /// Whether a pop on `nav` took `route` away: from its own stack, or, as
    /// a nested column left N0, with that column.
    func pops(_ route: RouteController, on nav: UINavigationController) -> Bool {
        route.lastStack === nav || (split.map {
            nav === $0.list && (route.lastStack === $0.detail || ($0.supplementary != nil && route.lastStack === $0.supplementary))
        } ?? false)
    }

    /// The coordinator of the pop that took `route` out of its stack: its
    /// stack's, or N0's while a nested column is what leaves (LLP 1127 D10).
    func popCoordinator(of route: RouteController) -> UIViewControllerTransitionCoordinator? {
        guard let stack = route.lastStack else { return nil }
        let columns = (split?.isPushedColumn(stack) == true ? split : nil) ?? tabSplits.values.first { $0.detail === stack }
        if let columns, !columns.isNested(stack) { return columns.list.transitionCoordinator ?? stack.transitionCoordinator }
        return stack.transitionCoordinator
    }

    /// An interactive pop's source on `nav` and the depth of the app's stack
    /// before it began. A nested column leaving N0 takes its top with it;
    /// beneath `.secondary`'s own routes sit root and any supplementary route (LLP 1127 D10).
    func popSource(_ transition: UIViewControllerTransitionCoordinator, on nav: UINavigationController) -> Swipe? {
        let from = transition.viewController(forKey: .from)
        if let split, nav === split.list {
            if from === split.detail {
                if split.listPop() != .closes { return nil }
                let beneath = 1 + (split.supplementaryNested ? split.supplementaryRoutes.count : 0)
                return split.detailRoutes.last.map { ($0.node, $0.key, beneath + split.detailRoutes.count) }
            }
            if let supplementary = split.supplementary, from === supplementary {
                if split.supplementaryPop() != .closes { return nil }
                return split.supplementaryRoutes.last.map { ($0.node, $0.key, 1 + split.supplementaryRoutes.count) }
            }
        }
        let beneath = split?.detail === nav ? 2 + (split?.supplementaryRoutes.count ?? 0) : 1
        return (from as? RouteController).map { ($0.node, $0.key, nav.viewControllers.count + beneath) }
    }

    /// Whether UIKit's pop of `.secondary` off N0, collapsed, only shows the column beneath (LLP 1127 D11, D12):
    /// `.secondary` keeps its routes and the router keeps them, unless the stack's first route says
    /// `navigationSplitRestore="none"`, or `.secondary` holds only its first route (with no intermediate column
    /// skipped by a history jump) and that route declares a Back of its own.
    func popOnlyShowsList(_ split: SplitIOS, detailRoutes: [RouteController]? = nil, listRoot: RouteController? = nil) -> Bool {
        let routes = detailRoutes ?? split.detailRoutes
        guard let first = routes.first else { return false }
        // Each route's node as the tree holds it now: a route written anew keeps its controller
        func live(_ route: RouteController) -> NodeView {
            routeIDs.compactMap { presenter.views[$0] }.first { $0.props["navigationKey"] == route.key } ?? route.node
        }
        let root = listRoot ?? (split.list.stackRoutes.first as? RouteController) ?? split.held.first
        if let root, live(root).props["navigationSplitRestore"] == "none" { return false }
        // History jump past `.supplementary` straight to `.primary` keeps trailing columns whole under `"auto"`.
        if split.triple, !split.supplementaryNested, !split.supplementaryRoutes.isEmpty { return true }
        return routes.count > 1 || !declaresBack(live(first))
    }

    /// Whether UIKit's pop of `.supplementary` off N0, collapsed, only shows `.primary` (LLP 1127 D11, D12).
    func popOnlyShowsPrimary(_ split: SplitIOS, supplementaryRoutes: [RouteController]? = nil, listRoot: RouteController? = nil) -> Bool {
        let routes = supplementaryRoutes ?? split.supplementaryRoutes
        guard let first = routes.first else { return false }
        func live(_ route: RouteController) -> NodeView {
            routeIDs.compactMap { presenter.views[$0] }.first { $0.props["navigationKey"] == route.key } ?? route.node
        }
        let root = listRoot ?? (split.list.stackRoutes.first as? RouteController) ?? split.held.first
        if let root, live(root).props["navigationSplitRestore"] == "none" { return false }
        return (routes.count + split.detailRoutes.count) > 1 || !declaresBack(live(first))
    }

    /// How the split's routes show against the stack's top (LLP 1127 D5):
    /// as the columns show them while nothing is presented over the split
    /// (`SplitIOS.showing`). A presentation covers what is under it first:
    /// under sheets the routes the columns show are shown and not live; a
    /// full-screen one hides them.
    var splitShown: (beside: [RouteController], under: [RouteController]) {
        guard let split else { return ([], []) }
        #if os(iOS)
        // A split's search says which column a person sees (`publishSplitSearch`), collapsed too, where the
        // columns show nothing beside: the detail it holds behind the list is under it
        if split.paired && !presenter.modalHost.routes.contains(where: { $0.kind == "fullscreen" }) {
            let list = split.searchOwner, detail = split.detail.topViewController as? RouteController
            let state = split.searchState
            let live = (state.primaryExposed ? [list] : []) + (state.detailExposed ? [detail] : [])
            let under = (state.primaryExposed ? [] : [list]) + (state.detailExposed ? [] : [detail])
            return (live.compactMap { $0 }, under.compactMap { $0 })
        }
        #endif
        let columns = split.showing, over = presenter.modalHost.routes
        if over.isEmpty { return columns }
        return ([], over.allSatisfy { NavigationRules.sheetLike($0.kind) } ? columns.beside + columns.under + [split.inspecting].compactMap { $0 } : [])
    }

    /// Each route the split shows beside the stack's top or under a pane
    /// over it, as the runner is told (claim kind 23 of `exact_host_covers`).
    var routesShown: [UInt32: BlockShown] {
        let shown = splitShown
        var routes: [UInt32: BlockShown] = Dictionary(shown.beside.map { ($0.node.id, BlockShown.beside) } + shown.under.map { ($0.node.id, BlockShown.under) },
                                                      uniquingKeysWith: { first, _ in first })
        // The detail UIKit keeps behind the folded list is out of sight, whatever is presented over it
        for route in split?.kept ?? [] { routes[route.node.id] = .hidden }
        if let (id, how) = placeholderShownClaim() { routes[id] = how }
        return routes
    }

    var stacksInPlace: Set<UInt32> {
        Set(allSplits.filter { !$0.controller.isCollapsed && !$0.adapting }.compactMap { ($0.list.stackRoutes.first as? RouteController)?.node.id })
    }

    /// Whether `view` is in the split's list column while the split is
    /// expanded: UIKit's sidebar, which keeps its look while UIKit hides it.
    /// A fold or an unfold changes the look once, as UIKit asks about it.
    func showsAsSidebar(_ view: UIView) -> Bool {
        sidebar(containing: view) != nil
    }

    /// Whether `view` sits in a leading column of an expanded split (primary sidebar, or
    /// supplementary column in a three-column split) that persistently highlights its chosen row
    /// and hides semantic disclosure chevrons (LLP 1127 D16).
    func keepsSelection(_ view: UIView) -> Bool {
        sidebar(containing: view) != nil || supplementaryColumn(containing: view) != nil
    }

    /// Whether `view` is in the split's inspector column, beside the detail, as UIKit shows a route there (LLP 1127 D7)
    func showsInInspector(_ view: UIView) -> Bool {
        #if os(iOS)
        guard let split, split.settlesExpanded, let column = split.inspector?.viewIfLoaded else { return false }
        return view.isDescendant(of: column)
        #else
        return false
        #endif
    }

    func sidebarMaterial(_ view: UIView) -> Bool {
        sidebar(containing: view)?.material == true
    }

    /// Paint `split`'s list column's ground again, its route's and its lists', and what covers a modal box with it
    /// (`syncModal`), after UIKit changed how the split shows or the column's style (LLP 1127 D3).
    private func paintSidebar(_ split: SplitIOS) {
        if self.split !== split { presenter.groupedLists?.sync(changed: nil) }
        split.paintSidebar()
        presenter.syncModal()
    }

    private func sidebar(containing view: UIView) -> SplitIOS? {
        func contains(_ columns: SplitIOS) -> Bool {
            columns.settlesExpanded && columns.list.stackRoutes.first?.viewIfLoaded.map(view.isDescendant(of:)) == true
        }
        if let split, contains(split) { return split }
        return tabSplits.values.first(where: contains)
    }

    private func supplementaryColumn(containing view: UIView) -> SplitIOS? {
        guard let split, split.triple, split.settlesExpanded,
              let route = split.supplementary?.stackRoutes.first?.viewIfLoaded,
              view.isDescendant(of: route) else { return nil }
        return split
    }

    /// The row of the split's leading column (primary or supplementary) whose next-column route
    /// shows, which stays selected; nil, keeping the row a person pressed, while a row's press
    /// has batches still to apply (`listPress`).
    func sidebarSelection(_ view: UIView) -> UInt32?? {
        if let columns = sidebar(containing: view) {
            guard columns.presses.isEmpty else { return nil }
            return columns === split ? detailRow : .some(columns.sidebarRow)
        }
        if let columns = supplementaryColumn(containing: view) {
            guard columns.supplementaryPresses.isEmpty else { return nil }
            return supplementaryRow
        }
        return .some(nil)
    }

    /// `detailRow(in:)` by the runner's rule; nil while the runner cannot
    /// say (`splitRule`).
    var detailRow: UInt32?? {
        guard let split, let root = split.list.stackRoutes.first as? RouteController else { return .some(nil) }
        guard let rule = splitRule(root) else { return nil }
        return .some(detailRow(split, in: rule, base: base(selectedStack).dropFirst().first))
    }

    /// The selected row in a three-column split's supplementary column; nil while the runner cannot say.
    var supplementaryRow: UInt32?? {
        guard let split, split.triple, let root = split.list.stackRoutes.first as? RouteController else { return .some(nil) }
        guard let rule = splitRule(root) else { return nil }
        let cols = split.partition(base(selectedStack))
        return .some(supplementarySelectedRow(split, in: rule, base: cols.detail.first))
    }

    /// The row whose detail shows, for the stack's base, its first route
    /// above the root below any presentation (r_b with b = 1, LLP 1127 D3),
    /// so a route pushed within the detail keeps the base's row: the row
    /// that links to the base (`StackSplit.rows`), else the row whose press
    /// brought it while it keeps that location, else, for a detail no row
    /// brought (one the app opened, at launch or after Back), the row the
    /// app marks current (`StackSplit.current`), as the Mac's split and the
    /// web's take it. Read from the router: the row the columns are being
    /// written for. None without a detail.
    func detailRow(_ split: SplitIOS, in rule: StackSplit?, base: RouteController?) -> UInt32? {
        guard let base else { return nil }
        if let row = rule?.rows[base.node.id] { return row }
        if let pressed = split.pressedRows[base.node.id], pressed.at == rule?.locations[base.node.id] { return pressed.row }
        return rule?.current
    }

    /// The row of a three-column split's supplementary list whose detail base (`P[2]`) shows.
    func supplementarySelectedRow(_ split: SplitIOS, in rule: StackSplit?, base: RouteController?) -> UInt32? {
        guard let base, let middle = rule?.middleSplit else { return nil }
        if let row = middle.rows[base.node.id] { return row }
        if let pressed = split.pressedSupplementaryRows[base.node.id], pressed.at == rule?.locations[base.node.id] { return pressed.row }
        return middle.current
    }

    /// A press of a row in the split's leading column (primary or supplementary), collapsed or
    /// expanded: a route that a batch the runtime makes during `press` brings or moves, which no
    /// row links to, is that row's while it keeps that location (LLP 1127 D3).
    func listPress(_ row: UInt32, in view: UIView, _ press: () -> Void) {
        guard let split, let sequence = presenter.session?.runtime.sequence else { return press() }
        if let list = split.list.stackRoutes.first?.viewIfLoaded, view.isDescendant(of: list) {
            split.presses.append(.init(row: row, after: sequence.newest))
            let index = split.presses.count - 1
            press()
            if split.presses.indices.contains(index) { split.presses[index].through = sequence.newest }
            endPress(split)
            return
        }
        if let supp = split.supplementary?.stackRoutes.first?.viewIfLoaded, view.isDescendant(of: supp) {
            split.supplementaryPresses.append(.init(row: row, after: sequence.newest))
            let index = split.supplementaryPresses.count - 1
            press()
            if split.supplementaryPresses.indices.contains(index) { split.supplementaryPresses[index].through = sequence.newest }
            endPress(split)
            return
        }
        press()
    }

    /// Each batch's sync, after its projection and before any hold, or a
    /// batch a split's move holds, at the hold (`holdForSplitMove`): credits presses from both
    /// primary and (in a triple split) supplementary columns, and owes a reveal (LLP 1127 D14).
    func creditPresses(_ split: SplitIOS, batch sequence: UInt64, stack: [NodeView]) {
        let base = stack.dropFirst().first.map { (id: $0.id, at: split.rule?.locations[$0.id]) }
        let before = split.lastBase
        split.lastBase = base
        let made = split.presses.indices.filter { split.presses[$0].after < sequence && sequence <= split.presses[$0].through }
        if let latest = made.last {
            for i in made { split.presses[i].landed = true }
            if stack.count > 1, (presenter.session?.routerRevision ?? 0) != split.syncedRevision { split.revealOwed = true }
            if let base, base.id != before?.id || base.at != before?.at, split.rule?.rows[base.id] == nil {
                split.pressedRows[base.id] = (split.presses[latest].row, base.at)
            }
        }
        if split.triple {
            let hasMiddle = stack.count > 1 && split.rule?.middleSplit?.route == stack[1].id
            let detailBase = hasMiddle ? stack.dropFirst(2).first.map { (id: $0.id, at: split.rule?.locations[$0.id]) } : nil
            let beforeDetail = split.lastDetailBase
            split.lastDetailBase = detailBase
            let madeSupp = split.supplementaryPresses.indices.filter {
                split.supplementaryPresses[$0].after < sequence && sequence <= split.supplementaryPresses[$0].through
            }
            if let latest = madeSupp.last {
                for i in madeSupp { split.supplementaryPresses[i].landed = true }
                if stack.count > 2, (presenter.session?.routerRevision ?? 0) != split.syncedRevision { split.revealOwed = true }
                if let detailBase, detailBase.id != beforeDetail?.id || detailBase.at != beforeDetail?.at,
                   split.rule?.middleSplit?.rows[detailBase.id] == nil {
                    split.pressedSupplementaryRows[detailBase.id] = (split.supplementaryPresses[latest].row, detailBase.at)
                }
            }
        }
    }

    /// End the presses once the session holds none of their batches, and
    /// show the sidebar's (and supplementary list's) row for the detail, which waited for them
    /// (`sidebarSelection`). Asked at each sync of the split once every
    /// press has had a batch credited and, with `poll`, each frame until
    /// then, for batches the session drops as changing nothing.
    private func endPress(_ split: SplitIOS, poll: Bool = true) {
        guard !split.presses.isEmpty || !split.supplementaryPresses.isEmpty else { return }
        if presenter.session?.batchesWaiting == true {
            if poll {
                DispatchQueue.main.asyncAfter(deadline: .now() + 1.0 / 60) { [weak self, weak presenter = livePresenter, weak split] in
                    guard let self, presenter != nil, let split else { return }
                    endPress(split)
                }
            }
            return
        }
        split.presses = []
        split.supplementaryPresses = []
        if !split.controller.isCollapsed {
            let changed = Set([split.listNode, split.rule?.middleSplit?.list].compactMap { $0 })
            if !changed.isEmpty { presenter.groupedLists?.sync(changed: changed) }
        }
    }

    #if EXACT_AGENT
    /// For `state window.split` (LLP 1127 D11): whether UIKit collapsed the
    /// split, its display mode and the list's width; each column's routes by
    /// key, `nested` while UIKit holds N1 in N0, `empty` while the detail is
    /// the empty page; the routes shown
    /// beside the stack's top and under a pane over it (D8); and the row
    /// whose detail shows, which the sidebar keeps selected while expanded.
    var splitObservation: [String: Any] {
        guard let split else { return ["installed": false] }
        let shown = splitShown
        let modes: [UISplitViewController.DisplayMode: String] = [.secondaryOnly: "secondaryOnly", .oneBesideSecondary: "oneBesideSecondary",
            .oneOverSecondary: "oneOverSecondary", .twoBesideSecondary: "twoBesideSecondary", .twoOverSecondary: "twoOverSecondary",
            .twoDisplaceSecondary: "twoDisplaceSecondary"]
        var observation: [String: Any] = ["installed": true, "collapsed": split.controller.isCollapsed, "nested": split.nested, "displayMode": modes[split.controller.displayMode] ?? "automatic",
                "listWidth": InspectionValue.r2(split.list.view.bounds.width),
                "list": split.list.stackRoutes.compactMap { ($0 as? RouteController)?.key }, "detail": split.detailRoutes.map(\.key),
                "empty": split.detail.topViewController === split.empty, "placeholder": split.empty.shown ? split.empty.root.map { Int($0.id) } ?? NSNull() : NSNull(), "inspector": split.inspecting.map { [$0.key] } ?? [], "beside": shown.beside.map(\.key), "under": shown.under.map(\.key),
                "row": (detailRow ?? nil).map { Int($0) } ?? NSNull()]
        if split.triple {
            observation["style"] = "triple"
            observation["supplementary"] = split.supplementaryRoutes.map(\.key)
            observation["supplementaryNested"] = split.supplementaryNested
            observation["supplementaryWidth"] = InspectionValue.r2(split.supplementary?.view.bounds.width ?? 0)
            observation["supplementaryRow"] = (supplementaryRow ?? nil).map { Int($0) } ?? NSNull()
            observation["detailNested"] = split.detailNested
        }
        #if os(iOS)
        if let search = split.pairedSearch, let field = search.field, let results = search.results {
            let state = split.searchState
            let covering = modalNavigation != nil || presenter.dialogs.top != nil || split.inspecting != nil
            let column = results.visible ? (results.coversList ? "primary" : "secondary") : nil
            let foreground = covering ? "presentation" : state.primaryForeground && state.primaryExposed
                ? (column == nil ? "primary" : "results") : state.detailExposed ? "secondary" : "primary"
            observation["search"] = [
                "field": Int(field.id), "value": field.props["value"] ?? "",
                "open": search.placesResultsInDetail ? search.open : search.controller.isActive,
                "active": search.controller.isActive, "root": results.root.map { Int($0.id) } ?? NSNull(),
                "column": column ?? NSNull(), "covered": results.root != nil && !results.visible,
                "foreground": foreground,
            ] as [String: Any]
        }
        #endif
        return observation
    }
    #endif

    /// The split goes. `releasing`, its routes leave its columns first, for
    /// the containers that take them next (`reshape`).
    func retireSplit(releasing: Bool = false) {
        guard let split else { return }
        #if os(iOS)
        FrameClock.shared.drop(split.searchState)
        split.searchState.showInstalledDetail()
        split.searchOwner?.detachSearch()
        #endif
        split.empty.releasePlaceholder()
        for nav in split.allNavigations {
            if releasing { release(nav) } else { retireStack(nav) }
        }
        split.controller.willMove(toParent: nil)
        split.controller.view.removeFromSuperview()
        split.controller.removeFromParent()
        self.split = nil
        primaryNavigation = nil
    }
}
#endif
