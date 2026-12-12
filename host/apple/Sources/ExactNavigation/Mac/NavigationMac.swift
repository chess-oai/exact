// @ref LLP 1038 D6; LLP 1035.001 D1/D6 — the web's hide-and-inert rule.
#if os(macOS)
import AppKit
import ExactKit

final class NavigationHost {
    unowned let presenter: Presenter
    private var refused: [UInt32: String] = [:]
    /// The tabpanels a root last hid or showed: one it stops naming shows again.
    private var panels: Set<UInt32> = []
    /// Each root's stack as last shown, its keys through its selected route.
    private var shown: [UInt32: [String]] = [:]
    init(presenter: Presenter) { self.presenter = presenter }
    /// Whether navigation holds per-node bookkeeping for `id`.
    func tracks(_ id: UInt32) -> Bool { refused[id] != nil || shown[id] != nil || keptSheets[id] != nil || declinedPopovers.contains(id) }
    /// LLP 1080.001 D3: a route or tabpanel this host hid (the web's
    /// hide-and-inert rule), which it inerts with it.
    func hides(_ node: NodeView) -> Bool { node.routeInert && (panels.contains(node.id) || node.props["navigationKey"] != nil) }
    /// The first navigation root, the stack that holds the route it shows
    /// and that route's place in it, as of the last batch: what the
    /// platform's Back leaves (BackMac.swift).
    private(set) var selection: (root: UInt32, stack: [UInt32], at: Int)?
    /// Whether a route mounted under that root, in any of its stacks, shows
    /// the platform's bar (does not say `navigationBar="none"`): what gives
    /// the window its toolbar (ToolbarMac.swift).
    private(set) var barRoute = false
    /// The first navigation root as of the last batch, its tabs as this
    /// host's views name them (`NavigationTabs`) and the tab whose stack
    /// holds the route it shows: what the sidebar reads (SidebarMac.swift).
    private(set) var root: (node: NodeView, tabs: NavigationTabs?, at: Int?)?
    /// Whether that root has no routes, in any of its stacks (BackMac.swift `routerRoot`).
    private(set) var routeless = false
    /// Whether the app's route table declares one location, asked of the
    /// runtime once a session (BackMac.swift `backPossible`).
    var oneLocation: Bool {
        if let asked = oneLocationAsked { return asked }
        guard let asked = presenter.session?.runtime.routeOneLocation() else { return false }
        oneLocationAsked = asked
        return asked
    }
    private var oneLocationAsked: Bool?
    /// @ref LLP 1115.002 D7.1 — the ground under each modal route that
    /// paints none of its own, by the route's id (`ModalGround`).
    private var grounds: [UInt32: ModalGround] = [:]
    /// @ref LLP 1115.002 D7.4 — the modal routes that are sheets as of the
    /// last batch, bottom to top, with what each sheet shows of its header
    /// (RouteSheetMac.swift), and why a route that is not one stays painted.
    private(set) var sheets: [(base: NodeView, route: NodeView, header: SheetHeader?)] = []
    /// @ref LLP 1123 D7 — the popover route shown as an `NSPopover`, and its popover while AppKit shows it
    /// (RoutePopoverMac.swift).
    var poppedRoute: (base: NodeView, route: NodeView)?
    var routePopover: RoutePopover?
    /// The presentations (their base routes' ids) whose popover AppKit declined to show beside its anchor, which stay
    /// window sheets while they are presented
    var declinedPopovers: Set<UInt32> = []
    var keptSheets: [UInt32: String] = [:]
    /// A batch that can have changed a header came since the sheets last showed theirs.
    var sheetsRead = false
    /// @ref LLP 1115.002 D4 — the selected stack as a list beside its detail (SplitMac.swift).
    private(set) lazy var split = SplitHost(presenter)
    /// @ref LLP 1115.002 D7.6 — the selected stack's full-screen routes, over the window's panes (RouteCoverMac.swift).
    private(set) lazy var cover = RouteCover(presenter)
    /// Whether the selected stack currently has a full-screen route covering the panes.
    private(set) var hasFullscreen = false
    /// What held the window's focus when the selected stack first had a full-screen route, with a field's
    /// selection. It takes the focus back when the stack has none, in a window with panes or without.
    private var coverFocus: RouteFocus?
    /// Its owner's incarnation: a list may renew the owner for another item meanwhile, which takes no focus back.
    private var coverFocusIncarnation: UInt64?
    /// The stack has no full-screen route any more and the focus has yet to return: a sheet on the window
    /// (a dialog's, an alert's, a route's) keeps its field inert until it has left.
    private var coverFocusWaiting = false
    /// The observer of that sheet's end, while one is waited for.
    private var coverSheetEnd: NSObjectProtocol?
    /// @ref LLP 1013.001 — a route's own entrance and exit (RouteTransitionMac.swift).
    private(set) lazy var transitions = RouteTransitions(presenter: presenter)
    var crossFading = false
    /// The modal route the root shows painted in the window, on its ground.
    var paintedModal: NodeView? {
        guard let selection, selection.at > 0, selection.stack.indices.contains(selection.at), let route = presenter.views[selection.stack[selection.at]],
              NavigationRules.sheetLike(route.props["navigationPresentation"]), !sheets.contains(where: { $0.route === route }),
              split.presentedInspector !== route else { return nil }
        return route
    }
    /// What is shown, read again with no batch: a sheet left, a window came.
    func resync() { project(Batch(ops: [], timers: false, motion: false, clock: nil, error: nil), reparented: [], concerned: true) }
    func sync(_ batch: Batch, reparented: Set<UInt32> = []) { project(batch, reparented: reparented, concerned: nil) }
    /// A stack's routes as authored, a route in its sheet's window among
    /// them. What else has left `node`'s views for a container of its own
    /// (a `dialog` in its sheet) is no route.
    func routes(in node: NodeView) -> [NodeView] {
        presenter.blocks.authored(NavigationTabs.routes(in: node), in: node.container).filter { $0.props["navigationKey"] != nil }
    }
    /// LLP 1080.001 D3: a modal route's ground is this host's view.
    func inspectionOwns(_ view: NSView) -> Bool { view is ModalGround }
    /// The page's ground changed colour: the grounds are painted again.
    func groundChanged() {
        for ground in grounds.values { ground.needsDisplay = true }
        split.groundChanged()
        cover.groundChanged()
    }
    func reset() {
        refused.removeAll(); panels.removeAll(); shown.removeAll(); declinedPopovers.removeAll(); selection = nil; barRoute = false; root = nil; routeless = false
        oneLocationAsked = nil; sheets = []; keptSheets.removeAll(); sheetsRead = false; crossFading = false; hasFullscreen = false
        split.reset(); cover.reset(); transitions.reset()
        clearCoverFocus()
        poppedRoute = nil
        if let shown = routePopover { routePopover = nil; shown.closing = true; shown.popover.close(); shown.finish() }
        for ground in grounds.values { ground.removeFromSuperview() }
        grounds.removeAll()
    }

    /// Read before the routes are gated: the gates take the focus from a node that becomes inert.
    private func rememberCoverFocus() {
        if coverFocusWaiting {
            coverFocusWaiting = false
            stopWatchingCoverSheet()
        }
        guard coverFocus == nil else { return }
        let window = presenter.viewport.window
        coverFocus = RouteFocus(window: window, owner: window.flatMap(presenter.dialogs.focusOwner))
        coverFocusIncarnation = presenter.keyTarget(coverFocus?.owner)?.incarnation
    }

    /// After the batch, when the cover has given its routes back, and after any sheet on the window has left:
    /// to a view that is still reachable, and only while nothing else in the window holds the focus.
    private func restoreCoverFocus() {
        guard coverFocusWaiting, let previous = coverFocus else { return }
        guard let window = previous.window, window === presenter.viewport.window, let owner = previous.owner else {
            return clearCoverFocus()
        }
        if window.attachedSheet != nil {
            if coverSheetEnd == nil {
                coverSheetEnd = NotificationCenter.default.addObserver(forName: NSWindow.didEndSheetNotification,
                    object: window, queue: nil) { [weak self] _ in
                    // The notification can arrive inside endSheet, before the dialog has restored its own focus.
                    SheetTransitions.run { [weak self] in self?.restoreCoverFocus() }
                }
            }
            return
        }
        guard presenter.dialogs.active == nil else { return }
        clearCoverFocus()
        guard owner.window === window, !owner.isHiddenOrHasHiddenAncestor, presenter.windowHoldsFocus(window),
              presenter.keyTarget(owner)?.inert != true, presenter.keyTarget(owner)?.incarnation == coverFocusIncarnation else { return }
        previous.restore()
    }

    /// A dialog painted in the window has no sheet whose end to hear.
    func dialogDidClose() {
        guard coverFocusWaiting, coverSheetEnd == nil else { return }
        presenter.afterBatch { [weak self] in self?.restoreCoverFocus() }
    }

    private func clearCoverFocus() {
        coverFocus = nil
        coverFocusWaiting = false
        stopWatchingCoverSheet()
    }

    private func stopWatchingCoverSheet() {
        guard let coverSheetEnd else { return }
        NotificationCenter.default.removeObserver(coverSheetEnd)
        self.coverSheetEnd = nil
    }

    deinit { stopWatchingCoverSheet() }

    /// A modal route painted in the window covers the route beneath it,
    /// which stays shown under it as a page stays under a sheet: where the
    /// route paints no background of its own, the page's ground is its
    /// surface. What the author wrote on the route (a colour, a gradient)
    /// is the surface. One in its sheet stands on the sheet's.
    private func ground(_ routes: [NodeView], inPanel: Bool, grounded: inout Set<UInt32>) {
        for route in routes {
            route.panelRouteRoot = inPanel && route === routes.first
            guard !route.panelRouteRoot, NavigationRules.sheetLike(route.props["navigationPresentation"]) else { continue }
            let painted = (route.cgColor("background_color")?.alpha ?? 0) > 0 || route.style["background_image"] != nil
            // In its sheet or inspector column the route stands on the platform's own ground (D7.4, LLP 1127 D14).
            guard !painted, !sheets.contains(where: { $0.route === route }), !presenter.dialogs.owns(route), split.presentedInspector !== route else { continue }
            grounded.insert(route.id)
            let ground = grounds[route.id] ?? ModalGround(presenter: presenter)
            grounds[route.id] = ground
            if ground.superview !== route {
                ground.frame = route.bounds
                route.addSubview(ground, positioned: .below, relativeTo: nil)
            }
        }
    }

    private func project(_ batch: Batch, reparented: Set<UInt32>, concerned: Bool?) {
        split.hearSplit(batch)
        let gating = presenter.inputGates.touched(by: batch, reparented: reparented)
        var subtrees = gating.subtrees
        // Whether a header can have changed: what the window's bar reads again for.
        let concerned = concerned ?? presenter.toolbar.mayChangeAHeader(batch)
        if concerned { sheetsRead = true }
        var sheeted: [(base: NodeView, route: NodeView, header: SheetHeader?)] = []
        var fullscreen: Int?
        var coveredRoutes: [NodeView] = []
        let hasTracked = !refused.isEmpty || !shown.isEmpty || !keptSheets.isEmpty || !declinedPopovers.isEmpty
        for op in batch.ops {
            // A row, or a symbol in one, came or changed: the split's painted list is read again (SplitMac.swift `veil`).
            if op.op == .create || op.op == .children || op.op == .props { split.rowsChanged = true }
            if op.op == .style || op.op == .frame, let id = op.nodeID { split.restyled(id) }
            if hasTracked, op.op == .destroy, let id = op.nodeID { refused.removeValue(forKey: id); shown.removeValue(forKey: id); keptSheets.removeValue(forKey: id); declinedPopovers.remove(id) }
        }
        func gate(_ node: NodeView, hidden: Bool, inert: Bool) {
            if node.isHidden != hidden || node.routeInert != inert { subtrees.insert(node.id) }
            node.isHidden = hidden
            node.routeInert = inert
        }
        var managed = Set<UInt32>()
        var grounded = Set<UInt32>()
        let roots = presenter.carrying("navigationBack")
        selection = nil
        barRoute = false
        root = nil
        routeless = false
        for nav in roots {
            // @ref LLP 1075.003 §3.7 — with tabs, each panel is a stack.
            let tabs = NavigationTabs.of(nav, presenter)
            let locate = { (key: String) -> (at: Int?, stacks: [[NodeView]]) in
                let stacks = tabs.map { $0.panels.map(self.routes(in:)) } ?? [self.routes(in: nav)]
                return (stacks.firstIndex { $0.contains { $0.props["navigationKey"] == key } }, stacks)
            }
            var key = nav.props["navigationKey"] ?? ""
            var (found, stacks) = locate(key)
            if found == nil {
                if refused[nav.id] != key {
                    refused[nav.id] = key
                    presenter.session?.log("navigationKey \"\(key)\" matches no route among the root's children or those of the tabpanels its tablist names; the stack is unchanged")
                }
                // D1: left alone, less the routes that left the tree (a closed sheet's).
                let declared = stacks.map { $0.map { $0.props["navigationKey"] ?? "" } }
                if let survivor = NavigationRules.survivor(of: shown[nav.id] ?? [], declared: declared) {
                    key = survivor
                    (found, stacks) = locate(key)
                }
            } else {
                refused.removeValue(forKey: nav.id)
            }
            if nav === roots.first {
                let routes = found.flatMap { stacks.indices.contains($0) ? stacks[$0] : nil } ?? []
                let selected = routes.firstIndex { $0.props["navigationKey"] == key }
                if let selected {
                    split.read(root: nav, routes: routes, selected: selected)
                    let inspector = split.presentedInspector
                    sheeted = sheetRoutes(routes, selected: selected, root: nav, concerned: concerned)
                        .filter { $0.route !== inspector && $0.base !== inspector }
                } else { split.readNone() }
                // The stack's root route says whether the window's content is full size (LLP 1123 D16)
                presenter.rootFullSizeContent = routes.first?.props["navigationFullSizeContent"].map { $0 == "true" }
                // The top presentation, a popover route with its anchor in the window, is an `NSPopover`, not a sheet;
                // a refusal lasts as long as its presentation does
                declinedPopovers = declinedPopovers.filter { id in sheeted.contains { $0.base.id == id } }
                poppedRoute = popoverRoute(of: sheeted)
                sheets = poppedRoute == nil ? sheeted : Array(sheeted.dropLast())
                // The stack's first full-screen route and what is pushed over it cover the window's panes (D7.6), less
                // the routes of a sheet or a popover and one a leaving sheet still holds.
                if let selected {
                    let throughSelected = routes[...selected]
                    fullscreen = throughSelected.indices.dropFirst().first { routes[$0].props["navigationPresentation"] == "fullscreen" }
                    if let fullscreen {
                        rememberCoverFocus()
                        if cover.targetController != nil {
                            let end = sheeted.first.flatMap { sheet in throughSelected.firstIndex { $0 === sheet.base } } ?? throughSelected.endIndex
                            coveredRoutes = throughSelected[..<end].dropFirst(fullscreen).filter { !presenter.dialogs.owns($0) }
                        }
                    }
                }
            }
            for routes in stacks { ground(routes, inPanel: nav === roots.first && presenter.root.window is RoutePanel, grounded: &grounded) }
            if nav === roots.first { root = (nav, tabs, tabs == nil ? nil : found); routeless = stacks.allSatisfy(\.isEmpty) }
            guard let at = found else {
                if nav === roots.first { transitions.reset() }
                managed.formUnion((tabs?.panels ?? []).map(\.id))
                continue
            }
            for (index, panel) in (tabs?.panels ?? []).enumerated() {
                gate(panel, hidden: index != at, inert: index != at)
                managed.insert(panel.id)
            }
            for (stack, routes) in stacks.enumerated() {
                // The selected stack shows the route the root names; another
                // keeps its top laid out under its hidden panel.
                let selected = stack == at ? routes.firstIndex { $0.props["navigationKey"] == key } ?? 0 : routes.count - 1
                if stack == at {
                    let before = shown[nav.id] ?? [], after = routes.prefix(selected + 1).map { $0.props["navigationKey"] ?? "" }
                    shown[nav.id] = after
                    if nav === roots.first {
                        let coverSize = routes.indices.contains(selected) && coveredRoutes.last === routes[selected]
                            ? cover.targetSize : nil
                        transitions.changed(from: before, to: after, stack: routes, at: selected, coverSize: coverSize)
                    }
                }
                if stack == at, nav === roots.first { selection = (nav.id, routes.map(\.id), selected) }
                if nav === roots.first, routes.contains(where: { $0.props["navigationBar"] != "none" }) { barRoute = true }
                let presentations = stack == at && nav === roots.first ? sheeted : []
                let lowest = presentations.first.flatMap { low in routes.firstIndex { $0 === low.base } }
                // Start where the sheets stand, or with the selected route painted in the window. Each painted
                // modal or full-screen route that composites over the page keeps the next route down visible.
                var visible = Set(presentations.map { $0.route.id })
                func showPainted(from start: Int) {
                    var painted = start
                    while routes.indices.contains(painted) {
                        let route = routes[painted]
                        guard visible.insert(route.id).inserted,
                              NavigationRules.sheetLike(route.props["navigationPresentation"]) || route.paintsOverPage else { break }
                        painted -= 1
                    }
                }
                showPainted(from: lowest.map { $0 - 1 } ?? selected)
                if stack == at, nav === roots.first, let beneath = transitions.held?.beneath,
                   let index = routes.firstIndex(where: { $0.id == beneath }) {
                    showPainted(from: index)
                }
                // A modal route waits for its sheet until the session is idle (LLP 1115.002 D7.5): hidden, with the
                // route it will stand over still live, so the focus stays where it is until the sheet takes it.
                func waits(_ route: NodeView) -> Bool { sheets.contains { $0.route === route && !presenter.dialogs.hasSheet(over: $0.base) } }
                let waitingTop = routes.indices.contains(selected) && waits(routes[selected])
                let focusedBelow = waitingTop ? lowest.map { low in
                    routes.lastIndex { route in sheets.contains { $0.route === route } && !waits(route) } ?? low - 1
                } : nil
                // A stack that splits (D4) shows its list (and middle column in three-column splits) beside the route its
                // detail pane shows, keeping those columns live. A modal route marked `navigationInspector` projects into
                // AppKit's trailing inspector column (LLP 1127 D14), leaving the active split columns visible and live beside it.
                let splits = stack == at && nav === roots.first && split.active, beside = splits ? split.shown?.detail : nil
                let middle = splits ? split.shown?.middle : nil
                let inspRoute = stack == at && nav === roots.first ? split.activeInspectorRoute : nil
                let covered = routes.indices.contains(selected) && NavigationRules.presents(routes[selected].props["navigationPresentation"]) && inspRoute == nil && !waitingTop
                for (index, route) in routes.enumerated() {
                    let waiting = waits(route)
                    // A route still in its sheet is shown until the sheet has gone (`DialogHost.syncRoutes`).
                    let leaving = presenter.dialogs.owns(route) && !sheeted.contains { $0.route === route }
                    let column = splits && (index == 0 || route === middle || route === beside)
                    let liveBeside = inspRoute != nil && (splits ? (index == 0 || route === middle || route === beside) : index == selected - 1)
                    // In a split pane, out of its hidden panel's views: hidden and inert by name.
                    let away = stack != at && split.holds(route)
                    // A route a push holds beneath its entrance stays shown, as does a route playing its
                    // exit, and they stay inert until the part ends.
                    let beneath = transitions.held?.beneath == route.id || transitions.exiting == route.id
                    let held = beneath || transitions.held?.arriving == route.id
                    gate(route, hidden: leaving ? route.isHidden : waiting || !beneath && (away || !(visible.contains(route.id) || column || liveBeside)),
                         inert: held || away || (index != selected && index != focusedBelow && !(splits && (index == 0 || route === middle) && !covered) && !liveBeside))
                }
            }
        }
        if roots.isEmpty { sheets = []; poppedRoute = nil; declinedPopovers.removeAll(); split.readNone(); transitions.reset() }
        for id in panels.subtracting(managed) {
            if let panel = presenter.views[id] { gate(panel, hidden: false, inert: false) }
        }
        panels = managed
        for id in Array(grounds.keys) where !grounded.contains(id) { grounds.removeValue(forKey: id)?.removeFromSuperview() }
        presenter.inputGates.settle(touched: gating.touched, subtrees: subtrees,
                                    liftedRoots: split.liftedPanes.flatMap { NodeView.committed($0.subviews) })
        hasFullscreen = fullscreen != nil
        cover.project(coveredRoutes)
        if fullscreen == nil, coverFocus != nil {
            coverFocusWaiting = true
            presenter.afterBatch { [weak self] in self?.restoreCoverFocus() }
        }
        // A sheet arrives and leaves after the batch has committed (LLP 1115.002 D7.5). One that will arrive is asked
        // for here, so that what the batch's action asks after it waits for it.
        if sheets.contains(where: { !presenter.dialogs.hasSheet(over: $0.base) }) { presenter.dialogs.routesArrive() }
        if !sheets.isEmpty || presenter.dialogs.entries.contains(where: \.route) { SheetTransitions.run { [weak presenter] in presenter?.dialogs.syncRoutes() } }
        // After the sheets: a route that leaves its sheet for a popover is the popover's once the sheet has let it go.
        if poppedRoute != nil || routePopover != nil { SheetTransitions.run { [weak self] in self?.syncPopover() } }
    }
}

/// @ref LLP 1115.002 D7.1 — the opaque surface of a modal route that paints
/// none: the page's ground, under everything the route holds (a child's
/// negative `z-index` included), at the route's size. It is no hit: a click
/// on it is a click on the route. A modal route is a sheet with a window of
/// its own (D7.4, RouteSheetMac.swift); this is the ground of one painted
/// in the window all the same (the driver's own chrome, a header its sheet
/// cannot take the title out of, no window) when the compiler gave it none
/// either (LLP 1116.009 D3 gives a route whose presentation it can read
/// the page's).
final class ModalGround: NSView {
    private weak var presenter: Presenter?
    init(presenter: Presenter) {
        self.presenter = presenter
        super.init(frame: .zero)
        autoresizingMask = [.width, .height]
        wantsLayer = true
        layer?.zPosition = -1
    }
    required init?(coder: NSCoder) { nil }
    override var isFlipped: Bool { true }
    override func draw(_ dirtyRect: NSRect) {
        (presenter?.opaqueGround ?? .windowBackgroundColor).setFill()
        // A capture's dirty rectangle is the captured view's, not this one's.
        bounds.intersection(dirtyRect).fill()
    }
    override func hitTest(_ point: NSPoint) -> NSView? { nil }
}
#endif
