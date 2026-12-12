// A route owns its content viewport and projects its scroll edges to UIKit.
#if os(iOS) || os(tvOS)
import UIKit
import ExactKit

#if os(iOS)
struct ProjectedBackAction {
    /// Whether Back was eligible from this route at the last projection (`canGoBack`).
    var allowed: Bool
    /// Whether Exact's `backAction` was active (`canGoBack && ownsBack`) at the last projection.
    var active: Bool
    /// Whether app code replaced or cleared `navigationItem.backAction` since `allowed` last changed.
    /// Public-API boundary (`AGENTS.md`): Exact attaches no UIKit KVO on `UINavigationItem.backAction`
    /// and keeps stock `UINavigationItem` for collapsed split Back compatibility. A non-nil custom action
    /// written during `.built` on an initially expanded split detail is preserved on collapse; a no-op
    /// `nil` to `nil` write while expanded cannot be observed until collapse installs Exact's action and
    /// fires `routeHatch(.changed)`, where clearing `backAction = nil` is then detected and preserved.
    var overriddenByHatch = false
    /// The `UIAction` read back from `navigationItem.backAction` after Exact installed it,
    /// compared by object identity so a hatch-built action reusing `exactBackActionID` is kept.
    weak var exactAction: UIAction?

    func owns(_ action: UIAction?) -> Bool {
        guard let action, let exactAction else { return false }
        return action === exactAction
    }
}

/// Exact's `UIAction` subclass used only while assigning `UINavigationItem.backAction` so
/// `copy(with:)` reports the exact `UIAction` instance UIKit's `@NSCopying` setter stored.
final class ExactBackAction: UIAction {
    var onCopy: ((UIAction) -> Void)?

    override func copy(with zone: NSZone? = nil) -> Any {
        let copied = super.copy(with: zone)
        if let action = copied as? UIAction {
            onCopy?(action)
        }
        return copied
    }
}
#endif

final class RouteController: UIViewController, UIScrollViewDelegate {
    let node: NodeView
    var key: String { node.props["navigationKey"] ?? "" }
    var usesPageViewport = false
    var pageScrollAxes: (x: Bool, y: Bool)?
    private(set) var contentViewport: Viewport?
    weak var bootSurface: UIView?
    var surface: UIView { bootSurface ?? view }
    var contentMount: UIView { contentViewport ?? surface }
    /// What Exact last projected into the navigation item, and that plus
    /// what the route hatch last saw; whether the hatch has run; the header
    /// lifted into the bar; the content scroll view a hatch was handed.
    var projectedSource: BarSource?, projected: HatchSource?
    /// True once `NavigationHost.end(_:)` has retired this route controller.
    var ended = false
    #if os(iOS)
    private struct WeakHostedBox {
        weak var hosted: HostedItemView?
    }
    private var trackedHostedViews: [WeakHostedBox] = []
    var backHistory: BackHistory?
    /// Exact's last projected `backAction` state; separates Back eligibility from stack/split posture.
    var projectedBackAction: ProjectedBackAction?
    /// True while Exact assigns `navigationItem.backAction` so re-entrant calls defer cleanly.
    var writingBackAction = false
    /// True while Exact assigns `navigationItem.hidesBackButton` so re-entrant hatches wait for the write to settle.
    var writingHidesBack = false
    /// Latest `(canGoBack, ownsBack, wasManaged)` requested while `writingBackAction` is true; replayed once the outer write finishes.
    var pendingBackProjection: (canGoBack: Bool, ownsBack: Bool, wasManaged: Bool)?
    weak var pendingBackOriginStack: UIViewController?
    var pendingBackOriginRegistered = false
    /// Incremented on every non-reentrant `projectBackAction` entry so a newer projection cancels any queued overflow turn.
    var backActionRequestEpoch: UInt64 = 0
    /// Bounds consecutive async `projectBackAction` overflow retries when a re-entrant callback oscillates `backAction`.
    var backActionOverflowRetries = 0
    /// Incremented at each `prepareRoutes` entry for this route to detect re-entrant trait or header updates.
    var prepareEpoch: UInt64 = 0
    /// Bounds consecutive deferred `prepareRoutes` retries when a callback oscillates `hidesBackButton`.
    var hidesBackDeferCount = 0
    #endif
    /// Source and projection epoch currently mid-flight in `enable`/`project`, suppressing
    /// premature same-source `routeHatch` calls before writes commit.
    var inFlightProject: (source: BarSource, epoch: UInt64)?
    #if os(iOS)
    /// Nesting counter while `searchField` is detaching, configuring placement, or attaching `c.search`.
    var searchPlacementDepth = 0
    /// Nesting counter while Exact is writing `navigationItem.searchController` (attach or detach) so
    /// re-entrant `prepareRoutes` defers `routeHatch` until after the outer setter commits.
    var writingSearchControllerDepth = 0
    /// Deferred `routeHatch` target recorded when `hatchRoute` or `searchField` ran mid-search sync.
    weak var deferredSearchHatchStack: UIViewController?
    weak var deferredSearchHatchHost: NavigationHost?
    #endif
    /// Incremented at each `project(_:into:shows:)` entry so re-entrant writes from an app's observer or hatch abort stale outer writes.
    var projectEpoch: UInt64 = 0
    /// Incremented on every `hatchRoute` dispatch so only a newer nested hatch suppresses `afterHatch()`.
    var hatchEpoch: UInt64 = 0
    #if os(iOS)
    /// Exact's last desired `hidesBackButton` state; a change projects it again.
    var projectedHidesBack: Bool?
    /// True when this route is the first route of an expanded split's detail column (no Back item).
    var expandedSplitRoot = false
    #endif
    /// `projectedSource` with every item's enabling left out: an item that is only enabled or disabled changes
    /// in place, on the item kept for it (`NavigationHost.enable`, `barItemsMade`).
    var projectedFaces: BarSource?
    var hatched = false
    /// Whether a route of its stack is beneath it, to go back to: written
    /// as the stack's routes are prepared, before UIKit shows any of them
    /// (`NavigationRules.bar`).
    var pushed = false
    /// Whether Exact's selection for the top edge waits for the route's first layout in a window (`topSelection`):
    /// never on iOS 27 or tvOS.
    private(set) var topSelectionWaits = false
    #if os(iOS)
    var bottomToolbar: BottomToolbarItems?
    #endif
    var liftedBottomRows: [NodeView] {
        #if os(iOS)
        bottomToolbar?.rows ?? []
        #else
        []
        #endif
    }
    var coveredBarNodes: [NodeView] {
        (lifted.map { [$0] } ?? barNodes) + [scoped].compactMap { $0 } + liftedBottomRows
    }
    weak var lifted: NodeView?
    var barNodes: [NodeView] = []
    /// The pictures the bar's faces draw (`NodeView.drawnByBar`).
    var barPictures: [UInt32] = []
    /// The filter tablist the search bar shows as its scope bar (LLP 1134).
    weak var scoped: NodeView?
    #if EXACT_INSPECT
    /// The header the bar shows the title of, and the node each bar item
    /// stands for (inspect mode selects them, InspectIOS.swift).
    weak var shownHeader: NodeView?
    var itemNodes: [ObjectIdentifier: UInt32] = [:]
    #endif
    private weak var hostRef: NavigationHost?
    var host: NavigationHost? {
        get { hostRef?.livePresenter != nil ? hostRef : nil }
        set { hostRef = newValue }
    }
    /// The cover follows UIKit's layout pass, where its transition's animation is installed.
    private(set) var safeAreaNeedsLayout = false
    weak var ownedScroll: NodeView?
    /// The scroller a large title collapses with (LLP 1075.003 Stage 3).
    weak var collapseScroll: NodeView?
    /// The physical scroller bound to UIKit; a node can replace its backend.
    var collapseScrollView: UIScrollView?
    /// Its insets were last taken with no bar shown (LLP 1130 D3), so a title's are measured afresh.
    var insetsBarless = false
    /// The resting incoming top band and top bar-region distance observed for the current configuration
    /// (`OwnerUpdateIOS.configuration`), used to filter pull-to-refresh stretching out of owner updates (LLP 1123 D9).
    var restingIncomingTop: (config: UInt64, top: CGFloat, regionTop: CGFloat?)?
    /// The scroller registered on the route's bottom edge (`registerEdges`, LLP 1123 rule 4).
    weak var edgeScroll: NodeView?
    /// The targets of the bar items projected from its header.
    var barPresses: [BarPress] = []
    /// The bar items last made, by node: one whose kind is unchanged is
    /// updated in place, so UIKit's glass animates the change (`barItemMade`).
    var barItemsMade: [UInt32: (item: HeaderShape.Item, bar: UIBarButtonItem, press: BarPress, menuFrom: UInt64?)] = [:]
    /// Last `tintAdjustmentMode == .dimmed` state each bar item image was baked for (`BarFaceIOS.swift`).
    var barItemDimmed: [UInt32: Bool] = [:]
    /// Kept bar item IDs currently mid-write so an aborted projection never trusts stale cache on retry.
    var dirtyBarItems: Set<UInt32> = []
    /// Whether the bar has been projected: the items of a later projection animate where it shows.
    var barProjected = false
    /// The space before each group, by the item that follows it.
    var barSpaces: [UInt32: UIBarButtonItem] = [:]
    /// The header's search field as UIKit's search controller (§9.6).
    var search: HeaderSearch?
    #if os(iOS)
    /// Whether Exact has already applied its one-time `definesPresentationContext = true` search default.
    var initializedSearchPresentationContext = false
    /// Where UIKit had put the search field when the route's filter was last projected (`searchLayout`, `scope`).
    var searchLayoutRead: SearchLayout?
    /// The last `searchLayout` read while the scene was not in the background.
    var foregroundSearchLayout: SearchLayout?
    #endif
    /// The title Exact drew from the heading's group, and the subtitle it
    /// wrote; whether the root's tablist was hidden when it last looked (§9.10).
    let titleInk = NavigationTitleInk()
    var titleView: HeaderTitleView?, subtitle: String?, tablistHidden: Bool?
    /// The route appeared, first or again after a cancelled swipe: a zoom
    /// push's landing hears it (ZoomPushIOS).
    var appeared: (() -> Void)?
    init(_ node: NodeView) {
        self.node = node
        super.init(nibName: nil, bundle: nil)
        #if !os(tvOS)
        navigationItem.leftItemsSupplementBackButton = true
        #endif
        #if os(iOS)
        registerForTraitChanges([UITraitPreferredContentSizeCategory.self]) { (c: RouteController, _: UITraitCollection) in c.reopenTitle() }
        registerForTraitChanges([UITraitHorizontalSizeClass.self]) { (c: RouteController, _: UITraitCollection) in c.widthClassChanged() }
        let moves = [UIScene.didEnterBackgroundNotification, UIScene.didActivateNotification, UIScene.didDisconnectNotification]
        sceneObservers = moves.map { name in
            NotificationCenter.default.addObserver(forName: name, object: nil, queue: .main) { [weak self] note in
                let scene = note.object as? UIScene, entered = note.name == UIScene.didEnterBackgroundNotification
                MainActor.assumeIsolated { self?.sceneMoved(scene, toBackground: entered) }
            }
        }
        #endif
    }
    /// Whether UIKit is making it appear as the destination of its stack's pop: from `viewIsAppearing` until
    /// `viewDidAppear`, or `viewDidDisappear` where the pop is cancelled. Its side insets are published afresh meanwhile, in the transition too: it left in whatever pose it was
    /// last sampled in, and UIKit can give it the new one later in the transition, after `viewIsAppearing` (LLP 1123,
    /// "When the host publishes it")
    var appearing = false
    /// Whether it is the destination of a pop of its stack now running: the transition goes to it, or to the controller
    /// that holds it in the stack, which was in the stack already (not moving to it), from one that has left the stack.
    /// A push, a replacement of the stack's top, a tab More pushes, and a sheet's route presented with its stack are not.
    private var isPopDestination: Bool {
        guard let nav = navigationController, let coordinator = nav.transitionCoordinator,
              let from = coordinator.viewController(forKey: .from), let to = coordinator.viewController(forKey: .to) else { return false }
        var held: UIViewController = self
        while let parent = held.parent, parent !== nav { held = parent }
        return to === held && !held.isMovingToParent && !nav.viewControllers.contains(from)
    }
    var hasAppeared = false
    override func viewDidAppear(_ animated: Bool) {
        super.viewDidAppear(animated)
        appearing = false
        hasAppeared = true
        #if os(iOS)
        if #unavailable(iOS 27.0) { finishInitialTitleLayout() }
        #endif
        appeared?()
        host?.presenter.flushPendingFocus()
    }
    required init?(coder: NSCoder) { nil }

    #if os(iOS)
    private nonisolated(unsafe) var sceneObservers: [NSObjectProtocol] = []
    /// The scene whose move to the background set the search field's hold, which its activation releases
    private weak var backgroundedScene: UIScene?
    deinit { for observer in sceneObservers { NotificationCenter.default.removeObserver(observer) } }

    func clearTrackedHostedBarEdges() {
        for box in trackedHostedViews {
            guard let hosted = box.hosted, hosted.reconcileEdgeOwner === self else { continue }
            hosted.edge = nil
            hosted.reconcileEdge = nil
            hosted.reconcileEdgeOwner = nil
        }
        trackedHostedViews = []
    }

    func installExactBackAction(_ action: ExactBackAction) -> (installed: UIAction?, replaced: Bool) {
        let wasWriting = writingBackAction
        writingBackAction = true
        defer { writingBackAction = wasWriting }
        var copiedIDs = Set<ObjectIdentifier>()
        action.onCopy = { copied in
            copiedIDs.insert(ObjectIdentifier(copied))
        }
        defer { action.onCopy = nil }
        navigationItem.backAction = action
        let current = navigationItem.backAction
        // `UINavigationItem.backAction` is `@NSCopying`, so `ExactBackAction.copy(with:)` captures
        // every synchronous copy UIKit makes without writing any public marker property on the action.
        let matched = current.map {
            $0 === action || copiedIDs.contains(ObjectIdentifier($0))
        } ?? false
        return (matched ? current : nil, !matched)
    }

    func clearExactBackAction() -> Bool {
        let wasWriting = writingBackAction
        writingBackAction = true
        defer { writingBackAction = wasWriting }
        navigationItem.backAction = nil
        return navigationItem.backAction != nil
    }

    /// Align each hosted bar item's edge from the currently visible items and effective Back presence.
    func reconcileHostedBarEdges() {
        guard !ended else { return }
        let item = navigationItem
        let left = item.leftBarButtonItems ?? []
        let right = item.rightBarButtonItems ?? []
        let allItems = left + right
        let liveHosted = allItems.compactMap { $0.customView as? HostedItemView }
        let liveIDs = Set(liveHosted.map(ObjectIdentifier.init))
        for box in trackedHostedViews {
            guard let hosted = box.hosted, !liveIDs.contains(ObjectIdentifier(hosted)),
                  hosted.reconcileEdgeOwner === self else { continue }
            hosted.edge = nil
            hosted.reconcileEdge = nil
            hosted.reconcileEdgeOwner = nil
        }
        trackedHostedViews = liveHosted.map(WeakHostedBox.init)
        guard !liveHosted.isEmpty else { return }
        let showsBack = pushed && !expandedSplitRoot
        let back = showsBack && !item.hidesBackButton && item.leftItemsSupplementBackButton
        for (items, edge) in [(left, HostedItemView.Edge.leading), (right, .trailing)] {
            let firstVisible = items.firstIndex { !$0.isHidden }
            for (index, bar) in items.enumerated() {
                guard let hosted = bar.customView as? HostedItemView else { continue }
                let nextEdge: HostedItemView.Edge? = index == firstVisible && (edge == .trailing || !back) ? edge : nil
                if hosted.edge != nextEdge { hosted.edge = nextEdge }
                if hosted.reconcileEdgeOwner !== self {
                    hosted.reconcileEdgeOwner = self
                    hosted.reconcileEdge = { [weak self] in self?.reconcileHostedBarEdges() }
                }
            }
        }
    }

    /// Whether the content rests at its top under the whole search field, where the field's hold applies
    /// (`HeaderSearch.backgroundedAtTop`). An active search's bar is left to UIKit (`searchField`).
    var restsWithWholeField: Bool {
        guard let search, search.showsWholeField, let host, !host.searching(self) else { return false }
        return host.contentScrollView(of: self).map(NavigationHost.restsAtTop) ?? false
    }

    /// A scene entered the background, or is active again or gone: the whole search field holds open while its scene is
    /// away with the content at rest at its top (`HeaderSearch.backgroundedAtTop`)
    func sceneMoved(_ scene: UIScene?, toBackground: Bool) {
        guard let scene else { return }
        if !toBackground {
            if scene === backgroundedScene { backgroundedScene = nil; search?.backgroundedAtTop = false }
            // A fold or a turn made in the background moves a projected filter, though no layout may follow
            // (`searchLayout`)
            if scene === viewIfLoaded?.window?.windowScene { filterPlacementMoved() }
            return
        }
        guard let search, scene === viewIfLoaded?.window?.windowScene, restsWithWholeField else { return }
        backgroundedScene = scene
        search.backgroundedAtTop = true
    }
    #endif

    /// D4's controller allocation and vertical bar, from the route's node (LLP 1123): the edges and bars its view lies
    /// under, and on iOS 27.1 whether its bars may move into the vertical bar, which UIKit's containers take from the
    /// child that shows, and which of its bar items and the tab bar compress first there; and D8's minimum margins.
    func followAllocation() {
        followMinimumMargins(of: node)
        let props = node.props
        let edges = Self.extendedEdges(props["navigationExtendedLayout"])
        var layoutChanged = false
        if edgesForExtendedLayout != edges { edgesForExtendedLayout = edges; layoutChanged = true }
        let opaque = props["navigationExtendsUnderOpaqueBars"] == "true"
        if extendedLayoutIncludesOpaqueBars != opaque { extendedLayoutIncludesOpaqueBars = opaque; layoutChanged = true }
        if layoutChanged, isViewLoaded {
            // Re-run the navigation container's layout so UIKit repositions the route wrapper view
            // between or under its bars when extended layout edges change on an open route (LLP 1123 D4)
            navigationController?.view.setNeedsLayout()
            view.superview?.setNeedsLayout()
            view.setNeedsLayout()
        }
        #if os(iOS)
        guard #available(iOS 27.1, *) else { return }
        let disabled = props["navigationVerticalBar"] == "disabled"
        if verticalBarDisabled != disabled {
            verticalBarDisabled = disabled
            setNeedsUpdateOfVerticalBarConfiguration()
        }
        let compression: UIVerticalBarCompressionBehavior = switch props["navigationVerticalBarCompression"] {
        case "prefers-bar-items": .prefersBarItems
        case "prefers-tab-bar": .prefersTabBar
        default: .automatic
        }
        if navigationItem.verticalBarCompressionBehavior != compression { navigationItem.verticalBarCompressionBehavior = compression }
        #endif
    }

    /// `navigationExtendedLayout`'s edges: `all` unsaid, `none`, or the edges it names.
    static func extendedEdges(_ word: String?) -> UIRectEdge {
        guard let word, word != "all" else { return .all }
        return word.split(separator: " ").reduce(into: []) { edges, edge in
            switch edge {
            case "top": edges.insert(.top)
            case "left": edges.insert(.left)
            case "bottom": edges.insert(.bottom)
            case "right": edges.insert(.right)
            default: break
            }
        }
    }

    #if os(iOS)
    /// Whether the route said `navigationVerticalBar="disabled"`.
    private var verticalBarDisabled = false
    /// Whether UIKit sets its bar in the vertical bar (an iPhone Duo).
    var inVerticalBar: Bool { traitCollection.placesVerticalBar && !verticalBarDisabled }
    @available(iOS 27.1, *)
    override var preferredVerticalBarBehavior: UIVerticalBarBehavior { verticalBarDisabled ? .disabled : .automatic }
    #endif
    // The session's view leaves its fit to UIKit's layout in the transition (`ExactView.sizeTransitionBegins`). UIKit
    // can still lay the route out while it moves its containers, and keeps the safe area it gave the route's view then:
    // one in a collapsed split's nested stack kept the cover display's landscape side inset back in portrait. Laying
    // the view out once the transition ends has UIKit give it the safe area of where it rests.
    override func viewWillTransition(to size: CGSize, with coordinator: any UIViewControllerTransitionCoordinator) {
        super.viewWillTransition(to: size, with: coordinator)
        host?.presenter.session?.view?.sizeTransitionBegins(coordinator)
        coordinator.animate(alongsideTransition: nil) { [weak self] _ in self?.viewIfLoaded?.setNeedsLayout() }
    }
    // The bar's height changed (a push to an inline title, a rotation, a
    // hatch): the route's content area follows (LLP 1075.003 §3.5), once
    // Exact's own writes settle (LLP 1123 D11). Like a native view controller,
    // this only invalidates layout and lets UIKit deliver the settled safe area
    // in its own layout pass (`viewDidLayoutSubviews`), skipping transient safe
    // areas during presentations, split adaptations, and search dismissals.
    override func viewSafeAreaInsetsDidChange() {
        super.viewSafeAreaInsetsDidChange()
        let stepped = SafeAreaSteps.isStepping
        SafeAreaSteps.react(self) { [weak self] in
            guard let self else { return }
            safeAreaNeedsLayout = true
            view.setNeedsLayout()
            // Synchronous layout only for Exact's own `SafeAreaSteps.stepping` writes so covers go out
            // as stepping ends (LLP 1123 D11); UIKit's own transitions (presentations, split moves,
            // search dismissals) deliver their settled safe area in `viewDidLayoutSubviews`.
            if stepped, !inPresentation, navigationController.flatMap({ self.host?.adaptingSplit(holding: $0) }) == nil {
                view.layoutIfNeeded()
            }
        }
    }
    /// Whether UIKit is presenting the route's controller or a container holding it.
    var inPresentation: Bool {
        sequence(first: self as UIViewController, next: \.parent).contains { $0.isBeingPresented }
    }
    // Back on a screen whose list pushed the one leaving: the row that was
    // tapped fades with the transition (LLP 1115.000 D11.3).
    override func viewWillAppear(_ animated: Bool) {
        super.viewWillAppear(animated)
        host?.presenter.groupedLists?.appearing(node, alongside: animated ? transitionCoordinator : nil)
        host?.presenter.rowCells.appearing(node, alongside: animated ? transitionCoordinator : nil)
    }
    override func viewIsAppearing(_ animated: Bool) {
        super.viewIsAppearing(animated)
        // Follow a tab UIKit selected with no call Exact hears (an app's own code selecting it) as its route
        // appears (`followSelection`)
        host?.followSelection(showing: self)
        appearing = isPopDestination
        // UIKit sized its block (LLP 1123 D2); a deferred boot already published from its holder.
        host?.presenter.owners.publish()
        // Run the edge passes that an app's selection owes it, whatever is under way, before the transition's first frame;
        // the covers follow below
        host?.runOwedScrollEdges(of: self)
        // Finish the destination's content and focus before UIKit displays it.
        host?.presenter.afterBatch { [weak self] in
            guard let host = self?.host else { return }
            host.coversChanged()
            // Its scrollers' bands (LLP 1130, 1131) were taken away while it was out of the
            // window under a pushed route, and no batch comes to give them back on a pop.
            host.presenter.reachPageEdges()
            if let pending = host.presenter.pendingFocusNode, host.isArriving(pending) {
                host.presenter.flushPendingFocus()
            }
            host.presenter.syncAccessibility()
            host.presenter.paintVisibleText()
        }
    }

    // Its route is laid out in this view's bounds (LLP 1123 D2).
    override func didMove(toParent parent: UIViewController?) {
        super.didMove(toParent: parent)
        if let nav = parent as? UINavigationController {
            host?.retintBarFaces(for: self, in: nav, onlyIfChanged: true)
        }
    }

    override func viewDidLayoutSubviews() {
        super.viewDidLayoutSubviews()
        guard !NodeView.probingScroll else { return }
        fitContentViewport()
        if safeAreaNeedsLayout {
            safeAreaNeedsLayout = false
            host?.coversChanged()
        }
        #if os(iOS)
        if let modal = (parent?.parent as? ModalController ?? parent as? ModalController),
           modal.fitted != nil, !modal.layingOutMountForFit {
            modal.fittedDidLayoutSubviews()
            if modal.settlingInitialFit { return }
        }
        #endif
        host?.presenter.owners.publish(route: self)
        if scrollEdgesOwed { host?.settleScrollEdges() }
        #if os(iOS)
        if #unavailable(iOS 27.0) { finishInitialTitleLayout() }
        if bottomToolbar != nil, let nav = navigationController { host?.layoutToolbarBadges(in: nav) }
        search?.bindEditor()
        search?.labelScopes()
        // A fold or a width class can move where a filter the bar projects belongs (LLP 1134 and 1135, amended)
        filterPlacementMoved()
        #endif
    }

    override func loadView() {
        let mount = PresentationMount()
        mount.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        view = mount
        paintBackdrop()
        node.movingRoute(into: view) { view.addSubview(node) }
    }

    /// The backdrop's colours last written, light and dark, and whether its ground was its own.
    private var backdropKey: (own: Bool, colours: [[Double]?])?
    /// Whether the route was on a split's column at its last backdrop.
    private var wasOnColumn = false
    /// The controller's view paints what shows behind the route: a dynamic colour resolved for the
    /// controller's current appearance, re-resolved by UIKit when it changes (a route loaded before
    /// its window has a trait collection would otherwise keep the light colour in dark mode), and
    /// written again when a batch changes it. A pushed route shows its backdrop (`backdrop`); a
    /// route under no background shows the system background, not white. A sheet is the route's own
    /// background where it has one, as a grouped sheet's surface is the grouped background (LLP
    /// 1116.021 D7, amending LLP 1115 D2), so no white band shows where the route stops above a
    /// keyboard's bar; else clear, over the surface its presentation paints
    /// (`ModalController.paintSurface`: UIKit's glass at a partial detent, LLP 1141.001 D3). What
    /// is behind the sheet is not, and dimming belongs to UIKit's presentation. A full-screen route
    /// that paints its own background is clear, as its presentation is (`NodeView.paintsOverPage`):
    /// the route paints it once, over the page. The route UIKit shows in a split's column, the sidebar
    /// or the inspector, is clear where its author wrote no ground, over the column UIKit paints (LLP
    /// 1127 D7).
    func paintBackdrop() {
        guard isViewLoaded else { return }
        let view = surface
        // The route's view takes its accent as its tint, which its backdrop in the tint is resolved by
        assign(view, \.tintColor, node.ownAccent)
        let modal = NavigationRules.sheetLike(node.props["navigationPresentation"])
        // A route on no ground its author wrote in a split's column, on the sidebar's material or the inspector's glass, is
        // on the column UIKit paints (LLP 1127 D3, D7): clear, so the detail under the column shows through it, and UIKit
        // draws the lists in it there. The boxes whose ground is the column's paint again as the route enters or leaves it.
        let navigation = host?.presenter.navigation
        let onColumn = !node.wrote("background_color") && (navigation?.sidebarMaterial(node) == true || navigation?.showsInInspector(view) == true)
        if onColumn != wasOnColumn {
            wasOnColumn = onColumn
            node.groundChanged()
            host?.presenter.groupedLists?.placeChanged(under: node)
        }
        let overPage = node.paintsOverPage || onColumn
        let colours = overPage ? []
            : modal ? [ownBackdrop(dark: false), ownBackdrop(dark: true)]
            : [backdrop(dark: false), backdrop(dark: true)]
        let unchanged = backdropKey.map { $0.own == modal && $0.colours == colours } ?? false
        guard view.backgroundColor == nil || !unchanged else { return }
        backdropKey = (modal, colours)
        if overPage { view.backgroundColor = .clear; return }
        // Where nothing is painted, the platform's surface (LLP 1115 D2).
        let system = UIColor.platformBackground(in: host?.presenter.root ?? view)
        view.backgroundColor = UIColor { [weak self] traits in
            let dark = traits.userInterfaceStyle == .dark
            let colour = modal ? self?.ownBackdrop(dark: dark, in: traits) : self?.backdrop(dark: dark, in: traits)
            return colour.map { TextEngine.color($0) } ?? (modal ? .clear : system.resolvedColor(with: traits))
        }
    }

    /// The route's own background, if it paints one; in `traits`, as the view's dynamic colour
    /// resolves it, the tint by the view's (`channels(_:in:)`), which is the route's accent.
    private func ownBackdrop(dark: Bool, in traits: UITraitCollection? = nil) -> [Double]? {
        if node.groundIsSheets { return nil }
        // A sidebar's route on the background the compiler gave it shows UIKit's material instead
        if node.groundIsSidebar { return nil }
        return Self.painted(node, dark: dark, in: traits)
    }
    private static func painted(_ node: NodeView, dark: Bool, in traits: UITraitCollection?) -> [Double]? {
        (traits.map { node.channels("background_color", in: $0) } ?? node.channels("background_color", dark: dark)).flatMap { $0.count < 4 || $0[3] > 0 ? $0 : nil }
    }

    /// What shows behind the route where it paints nothing: its own
    /// background, else the nearest one its logical ancestors paint — its
    /// tabpanel's, then the boxes up to the root — as the web shows them
    /// through a transparent route (LLP 1116 D2: a root's
    /// `-exact-grouped-background` under every screen).
    func backdrop(dark: Bool, in traits: UITraitCollection? = nil) -> [Double]? {
        let painted = { (n: NodeView) in Self.painted(n, dark: dark, in: traits) }
        if let own = ownBackdrop(dark: dark, in: traits) { return own }
        guard let host, let root = host.container else { return nil }
        var next: UIView? = host.logicalParent(of: node)
        while let v = next {
            if let n = v as? NodeView, let colour = painted(n) { return colour }
            if v === root { break }
            next = v.superview
        }
        return nil
    }
    func mount() {
        loadViewIfNeeded()
        let view = surface
        if usesPageViewport, contentViewport == nil {
            let scroll = Viewport(frame: view.bounds)
            scroll.documentNode = node
            scroll.autoresizingMask = [.flexibleWidth, .flexibleHeight]
            scroll.contentInsetAdjustmentBehavior = .never
            KeyboardDrag.bind(scroll, to: node) // It scrolls the route's overflow
            #if os(iOS)
            scroll.scrollsToTop = false
            #endif
            scroll.delegate = self
            view.addSubview(scroll)
            contentViewport = scroll
            // The bar's top edge may have taken its list before the page had this viewport: a launch
            // projects once before `interactiveWidget` is read. `select` follows a list taken later
            followTopEdge(contentScrollView(for: .top))
        } else if !usesPageViewport, let scroll = contentViewport {
            contentViewport = nil
            KeyboardDrag.bind(scroll, to: nil) // retired: no longer the route's
            host?.presenter.pinnedRoom.clearImplicit(scroll)
            if scroll.writtenWhole { ScrollInsetsIOS.release(scroll) }
            node.movingRoute(into: view) { view.addSubview(node) }
            scroll.removeFromSuperview()
        }
        if node.superview !== contentMount { node.movingRoute(into: contentMount) { contentMount.addSubview(node) } }
        host?.presenter.regrid(node) // from the controller's view, a grid origin of its own
    }

    /// The route's room for the keys, and its page viewport's frame, extent and inset.
    func fitContentViewport(in block: CGRect? = nil) {
        guard let scroll = contentViewport, let host else { return }
        let presenter = host.presenter
        let view = surface
        var fitsPairedSearch = false
        var pairedFallbackOverlap: CGFloat = 0
        #if os(iOS)
        // The keys as the route's safe area under a search in the bar, read once the ledger's writes
        // settle, since a write's layout would read a prefix of them
        if let (_, search, occupancy) = host.pairedSearchOccupancy(for: self, in: view) {
            fitsPairedSearch = true
            // The list clears the keys while the results hide, and under `resizes-visual` while results beside it leave
            // it in view; under `resizes-content` the kernel shortens it once the results show
            let fallbackLive = search.results?.visible != true
                || (presenter.keyboardPolicy == "resizes-visual" && search.results?.coversList != true)
            if fallbackLive, presenter.keyboardPolicy != "overlays-content", !SearchClearance.ignoresKeyboard(node),
               !presenter.hasKeyboardScroller(in: node) {
                let safeAllocation = (block ?? presenter.owners.block(in: view)).intersection(view.bounds.inset(by: view.ordinaryBand ?? view.safeAreaInsets))
                var residual = occupancy
                if node.props["keyboardAvoidance"] == "none" { residual.bar = .null }
                pairedFallbackOverlap = min(safeAllocation.height, max(0, residual.bottomDepth(in: safeAllocation)))
            }
        }
        #endif
        let oldSize = scroll.bounds.size, oldContent = scroll.contentSize, oldInset = scroll.contentInset
        let allocation = block ?? presenter.owners.block(in: view)
        let frame = ExactEnv.authoredChrome ? allocation : view.bounds
        if scroll.frame != frame { scroll.frame = frame }
        scroll.scrollsX = pageScrollAxes?.x ?? true
        scroll.scrollsY = pageScrollAxes?.y ?? true
        let laid = node.laidOutBox, placed = node.placedFrame
        let extent = CGSize(width: max(laid.width, node.style["overflow_x"]?.string == "visible" || node.style["overflow_x"] == nil ? node.content.width : 0),
                            height: max(laid.height, node.style["overflow_y"]?.string == "visible" || node.style["overflow_y"] == nil ? node.content.height : 0))
        // An axis the root does not scroll keeps its extent: CSS `overflow: hidden` still
        // scrolls programmatically (a fragment, `scrollIntoView`). A person's scroll
        // leaves it (`ScrollView.admitsPan`).
        let size = CGSize(width: max(allocation.width, placed.minX + extent.width), height: max(allocation.height, placed.minY + extent.height))
        if scroll.contentSize != size { scroll.contentSize = size }
        // Keep drawing under the keyboard while the content clears its occupied area
        var overlap = max(0, frame.maxY - allocation.maxY)
        if !fitsPairedSearch, presenter.keyboardPolicy == "resizes-visual", presenter.ownsKeyboard(in: view),
           let top = presenter.keyboardTop, let window = view.window {
            let keys = view.convert(CGPoint(x: 0, y: top), from: window).y
            overlap = min(allocation.height, max(0, allocation.maxY - keys))
        }
        overlap = max(overlap, pairedFallbackOverlap)
        if overlap > 0 {
            presenter.pinnedRoom.adoptImplicit(scroll, in: view)
        } else if scroll.writtenWhole || presenter.keyboardTop == nil || !presenter.ownsKeyboard(in: view) {
            presenter.pinnedRoom.clearImplicit(scroll)
        }
        ScrollInsetsIOS.writeImplicitKeyboard(scroll, in: view, amount: overlap)
        if !scroll.scrollsItself, oldSize != scroll.bounds.size || oldContent != size || oldInset != scroll.contentInset {
            let offset = PixelGrid.offset(scroll.contentOffset, in: scroll)
            if !PixelGrid.same(offset, scroll.contentOffset, in: scroll) { ScrollView.writingOffset { scroll.contentOffset = offset } }
        }
    }

    func scrollViewDidScroll(_ scrollView: UIScrollView) {
        guard let scroll = contentViewport, scrollView === scroll, let presenter = host?.presenter else { return }
        presenter.owners.publish()
        presenter.stickies.scrolled(node.id)
        #if os(iOS)
        presenter.textSelection.scrolled(scrollView)
        #endif
        presenter.transformGeometry.changed()
        presenter.videoVisibility?.changed()
        presenter.scrollPump.scrolled(nil)
        FrameSampler.scrolled(scrollView, in: presenter.session, person: false)
        presenter.session?.frameHealth.trackScrolled(scrollView)
        node.repaintThrough()
    }

    func scrollViewWillBeginDragging(_ scrollView: UIScrollView) {
        host?.presenter.scrollPump.dragBegan(scrollView)
        #if os(iOS)
        host?.presenter.textSelection.scrollWillBeginDragging(scrollView)
        #endif
        host?.presenter.elementScrolls.userScrolled(scrollView)
        if let session = host?.presenter.session { session.frameHealth.beginScroll(scrollView, session: session) }
    }
    #if os(iOS) || DEBUG
    /// Leaves UIKit's rest as UIKit proposed it unless a pinch just lifted from the page, as the session's viewport does
    /// (`ScrollPump`), and checks the page has no range on an axis it does not scroll
    func scrollViewWillEndDragging(_ scrollView: UIScrollView, withVelocity velocity: CGPoint, targetContentOffset: UnsafeMutablePointer<CGPoint>) {
        #if os(iOS)
        host?.presenter.scrollPump.scrollViewWillEndDragging(scrollView, withVelocity: velocity, targetContentOffset: targetContentOffset)
        #endif
        #if DEBUG
        if let scroll = contentViewport, scrollView === scroll { scroll.assertKernelRangeOnHiddenAxes() }
        #endif
    }
    #endif
    func scrollViewDidEndDragging(_ scrollView: UIScrollView, willDecelerate decelerate: Bool) {
        if !decelerate { host?.presenter.session?.frameHealth.endScroll(scrollView); host?.presenter.scrollPump.scrollEnded() }
    }
    func scrollViewDidEndDecelerating(_ scrollView: UIScrollView) {
        host?.presenter.session?.frameHealth.endScroll(scrollView)
        host?.presenter.scrollPump.scrollEnded()
    }

    func scrollViewDidEndScrollingAnimation(_ scrollView: UIScrollView) {
        host?.presenter.elementScrolls.revealEnded(scrollView)
    }

    /// The tabpanel the route was last projected from (`NavigationHost.tabIndex(ofRoute:)`).
    var panel: UInt32?

    /// Whether UIKit has held this route in a stack since a pop of it last
    /// reached the router (`NavigationHost.followPops`), and the navigation
    /// controller that last held it. With these a route of the router's that
    /// no stack holds is told apart: one UIKit popped, or one the app asked
    /// for that Exact has not written yet.
    var held = false
    weak var lastStack: UINavigationController?
    /// The stack the router last gave the route (`NavigationHost.prepareRoutes`), which UIKit places it in when it is
    /// written there: its title waits by that stack until then (`topSelection(for:)`).
    weak var arriving: UINavigationController?

    /// The route's node, left in place after a batch removed the route while
    /// UIKit still shows it (`NavigationHost.prepare`), until UIKit takes the
    /// route's view out of the window.
    private(set) var retiringRoot: NodeView?
    func retire() {
        retiringRoot = node
        // Switching tabs during a pop can detach its view without completing the disappearance.
        guard let mount = view as? PresentationMount, mount.window != nil else { return finishRetirement() }
        mount.didLeaveWindow = { [weak self, weak mount] in
            // UIKit can move a view between parents in one turn. Finish outside its hierarchy callbacks.
            DispatchQueue.main.async {
                if mount?.window == nil { self?.finishRetirement() }
            }
        }
    }

    /// Gives back its page's scroller as the route ends: it no longer scrolls for the node (`KeyboardDrag.bind`).
    func releasePage() {
        if let scroll = contentViewport {
            KeyboardDrag.bind(scroll, to: nil)
            host?.presenter.pinnedRoom.clearImplicit(scroll)
            if scroll.writtenWhole { ScrollInsetsIOS.release(scroll) }
        }
    }
    private func finishRetirement() {
        guard let retiringRoot else { return }
        self.retiringRoot = nil
        #if os(iOS)
        if let view = viewIfLoaded { node.presenter?.flightHost.dropHolds(leaving: view) }
        #endif
        releasePage()
        (viewIfLoaded as? PresentationMount)?.didLeaveWindow = nil
        retiringRoot.removeFromSuperview()
    }
    /// The pixels `freeze` laid over the route.
    weak var frozen: UIView?
    #if os(iOS)
    /// The `navigationSource` it zooms by, whose element the zoom carries.
    var zoomSource: String? {
        guard #available(iOS 18.0, *), preferredTransition != nil else { return nil }
        return node.props["navigationSource"]
    }
    #endif
    /// The exit it declares, kept while it is its stack's top: it has left
    /// the tree when UIKit asks for its pop's animator (RouteTransitionIOS).
    var exitPart: RoutePart?
    override func viewDidDisappear(_ animated: Bool) {
        super.viewDidDisappear(animated)
        // A transition that made it appear was cancelled
        appearing = false
        hasAppeared = false
        #if os(iOS)
        // Off the screen, the route leaves its scene's background hold too
        backgroundedScene = nil
        search?.backgroundedAtTop = false
        #endif
        finishRetirement()
    }

    // Follow UIKit moving this route into another controller (`NavigationHost.moved(into:)`)
    override func willMove(toParent parent: UIViewController?) {
        super.willMove(toParent: parent)
        guard let parent else { return }
        held = true
        if let nav = parent as? UINavigationController {
            lastStack = nav
            host?.retintBarFaces(for: self, in: nav, onlyIfChanged: true)
        }
        host?.moved(into: parent)
        host?.moved(root: self)
    }

    private(set) var nativeContentScrollEdges: NSDirectionalRectEdge = []
    /// An app changed the top or bottom selection, and the edge passes and covers that follow are owed
    /// (`NavigationHost.scrollEdgesChanged`)
    var scrollEdgesOwed = false
    var nativeContentScroller: NodeView? { nativeScroller(for: .top) }

    /// The route's node whose scroll view UIKit holds on `edge`, the route's document page's included; nil for none or
    /// for a view outside the route.
    func nativeScroller(for edge: NSDirectionalRectEdge) -> NodeView? {
        guard let selected = contentScrollView(for: edge) else { return nil }
        var owner = (selected as? Viewport)?.documentNode
        var ancestor = selected.superview
        while owner == nil, let view = ancestor {
            if let node = view as? NodeView, node.scrollView === selected { owner = node }
            ancestor = view.superview
        }
        return owner.flatMap { $0 === node || $0.isDescendant(of: node) ? $0 : nil }
    }

    /// Exact's selection for the top edge: the scroller the route registers there (`registerEdges`), which its title
    /// collapses with.
    var automaticTopScroll: UIScrollView? { collapseScrollView }
    /// Exact's selection for the bottom edge: the scroller the route registers there.
    var automaticBottomScroll: UIScrollView? { edgeScroll?.scrollView }

    /// Select Exact's scroller for an edge the app leaves automatic. UIKit
    /// makes an automatic selection by finding the scroll view itself, and it
    /// cannot find an authored scroller through the route's views, so Exact's
    /// selection stands in for it. An app's native selection holds the edge
    /// until it selects nil, UIKit's automatic selection, again.
    func projectContentScrollView(_ scrollView: UIScrollView?, for edge: NSDirectionalRectEdge) {
        #if os(iOS)
        if #unavailable(iOS 27.0), edge == .top {
            projectTopScrollForInitialTitle(scrollView)
            return
        }
        #endif
        guard nativeContentScrollEdges.intersection(edge).isEmpty else { return }
        select(scrollView, for: edge)
    }

    /// Exact's selection for the top edge: `automaticTopScroll`, or before iOS 27 none while the route waits
    /// (`topSelection`).
    var wantedTopScroll: UIScrollView? {
        #if os(iOS)
        if #unavailable(iOS 27.0) { return topSelection(for: automaticTopScroll) }
        #endif
        return automaticTopScroll
    }

    #if os(iOS)
    /// Whether the route is a large-title root not yet laid out in a window with its stack. Before iOS 27, UIKit keeps
    /// such a root's title inline when its stack is laid out, or its scroller selected, before the stack first enters a
    /// window (measured on iOS 26.0 and 26.5; iOS 27.0 opens the title either way). A stack that has been laid out in a
    /// window keeps its open title through a layout out of one: a tab left, a full-screen cover.
    func waitsForInitialTitleLayout(in nav: UINavigationController?) -> Bool {
        guard let nav, !pushed, navigationItem.largeTitleDisplayMode == .always, nav.navigationBar.prefersLargeTitles,
              let stack = host?.stacks[ObjectIdentifier(nav)] else { return false }
        // A stack first shown with a route pushed over its root is laid out by that route: the root goes on waiting
        // for its own layout in the window
        return stack.laidOutInWindow ? topSelectionWaits && viewIfLoaded?.window == nil : nav.viewIfLoaded?.window == nil
    }

    /// What Exact selects for the top edge when it wants `scrollView` there before iOS 27: none while the route waits
    /// (`waitsForInitialTitleLayout`), which `topSelectionWaits` then says.
    func topSelection(for scrollView: UIScrollView?) -> UIScrollView? {
        let nav = arriving ?? navigationController
        // A presented stack's root takes its scroller before the presentation: selected at its first layout there, UIKit
        // restarts the scroll edge effect's animations every frame (iOS 26.5), and nothing settles.
        topSelectionWaits = scrollView != nil && !nativeContentScrollEdges.contains(.top)
            && host?.isPresented(nav) != true && waitsForInitialTitleLayout(in: nav)
        return topSelectionWaits ? nil : scrollView
    }

    /// Select `topSelection(for:)` for the top edge, which also takes back a selection made before the route waited.
    /// Returns whether UIKit's selection changed.
    @discardableResult
    func projectTopScrollForInitialTitle(_ scrollView: UIScrollView?) -> Bool {
        let selection = topSelection(for: scrollView)
        guard !nativeContentScrollEdges.contains(.top) else { return false }
        let changes = contentScrollView(for: .top) !== selection
        select(selection, for: .top)
        return changes
    }

    /// The route is laid out in a window: its stack has been, and a selection that waited for that is made.
    func finishInitialTitleLayout() {
        guard view.window != nil, let nav = navigationController else { return }
        host?.stacks[ObjectIdentifier(nav)]?.laidOutInWindow = true
        if topSelectionWaits, projectTopScrollForInitialTitle(automaticTopScroll) { nav.navigationBar.setNeedsLayout() }
    }
    #endif

    /// An app's selection; Exact's own goes through `projectContentScrollView`.
    override func setContentScrollView(_ scrollView: UIScrollView?, for edge: NSDirectionalRectEdge) {
        let edges = edge.intersection([.top, .bottom])
        if let scrollView {
            let changed = !nativeContentScrollEdges.isSuperset(of: edges)
                || (edges.contains(.top) && contentScrollView(for: .top) !== scrollView)
                || (edges.contains(.bottom) && contentScrollView(for: .bottom) !== scrollView)
            // Record only the top and bottom edges: UIKit takes no other
            nativeContentScrollEdges.formUnion(edges)
            select(scrollView, for: edge)
            if changed { host?.scrollEdgesChanged(self) }
        } else {
            // An app's nil makes the edges it selected automatic again, and the navigation host
            // selects them as for a route no app touched. UIKit gets the nil first: the passes take
            // an edge's current scroll view for Exact's last selection and would undo its insets.
            let released = nativeContentScrollEdges.intersection(edge)
            guard !released.isEmpty else { return }
            nativeContentScrollEdges.subtract(released)
            select(nil, for: released)
            host?.scrollEdgesChanged(self)
        }
        #if os(iOS)
        if edge.contains(.top) { host?.presenter.syncScrollsToTop() }
        #endif
    }

    // A plain tab's tab bar follows the route's scroll views as a navigation controller's follows its top's.
    private func select(_ scrollView: UIScrollView?, for edge: NSDirectionalRectEdge) {
        super.setContentScrollView(scrollView, for: edge)
        (parent as? PlainTab)?.setContentScrollView(scrollView, for: edge)
        if edge.contains(.top) { followTopEdge(scrollView) }
    }

    private var topEdgeWatch: NSKeyValueObservation?
    /// iOS 26 draws the bar's edge effect on the outermost scroll view under it, which for a route
    /// whose scroller (a list) lies in its page is the page's viewport, not that scroller (measured
    /// on iOS 27: UIKit alone does the same with a table view in a scroll view). So the viewport's
    /// top effect stands in for the list's (LLP 1077 D16): it shows only while the list is scrolled
    /// from its top, as UIKit's does over a list that is the controller's own, in the list's style,
    /// and not where the list hides its top. A list that says nothing is `automatic`: the rows
    /// blurred and faded under the whole bar to a line at its foot, as a UIKit or SwiftUI list or
    /// scroll view draws them there (iOS 27, measured). A route node that sets any aspect of its
    /// edge effect (LLP 1123 D14) stops the follow: the top shows again, or stays as it stands where
    /// the node hides its own top, in UIKit's style.
    private func followTopEdge(_ scrollView: UIScrollView?) {
        topEdgeWatch = nil
        guard #available(iOS 26.0, tvOS 26.0, *), let page = contentViewport else { return }
        topEdgeRead = (node.setsEdgeEffect, node.edgeEffectHidden(.top))
        guard let scrollView, scrollView !== page, !node.setsEdgeEffect else {
            if page.topEdgeEffect.style != .automatic { page.topEdgeEffect.style = .automatic }
            if page.topEdgeEffect.isHidden, !node.edgeEffectHidden(.top) { page.topEdgeEffect.isHidden = false }
            return
        }
        showTopEdge(of: scrollView)
        topEdgeWatch = scrollView.observe(\.contentOffset) { [weak self] sv, _ in self?.showTopEdge(of: sv) }
    }

    /// The viewport's top shows `list`'s own top effect while `list` is scrolled from its top.
    private func showTopEdge(of list: UIScrollView) {
        guard #available(iOS 26.0, tvOS 26.0, *), let page = contentViewport else { return }
        let own = list.topEdgeEffect
        let hidden = own.isHidden || list.contentOffset.y <= 0.5 - list.adjustedContentInset.top
        if page.topEdgeEffect.style != own.style { page.topEdgeEffect.style = own.style }
        if page.topEdgeEffect.isHidden != hidden { page.topEdgeEffect.isHidden = hidden }
    }

    /// What `followTopEdge` last read of the node's own edge effect: whether it sets one, and whether it hides its top.
    private var topEdgeRead: (sets: Bool, hidden: Bool)?
    /// Follows the top edge again where a restyle of the node changed what `followTopEdge` read of
    /// it, and otherwise shows the followed list's effect again, which a restyle of the list changes.
    func refollowTopEdge() {
        guard let read = topEdgeRead else { return }
        guard read == (node.setsEdgeEffect, node.edgeEffectHidden(.top)) else { return followTopEdge(contentScrollView(for: .top)) }
        if topEdgeWatch != nil, let list = contentScrollView(for: .top) { showTopEdge(of: list) }
    }
}

extension RouteController {
    /// Whether a presentation covers this route, which then keeps its own safe area under the keys (LLP 1123 D7):
    /// its controller, or one that holds it, presents another, an active search controller aside (UIKit presents one
    /// over its field's context, covering nothing).
    var presentedOver: Bool {
        sequence(first: self as UIViewController, next: \.parent).contains { c in
            c.presentedViewController.map { !($0 is UISearchController) && !$0.isBeingDismissed } == true
        }
    }
}

#endif
