// @ref LLP 1127.000 D1–D3 — project the list's authored results into UIKit's search viewport.
#if os(iOS) || os(tvOS)
import ExactKit
import UIKit

#if os(iOS)
final class HeaderSearchResults: UIViewController, SearchResultsOwnerFilter {
    private weak var hostRef: NavigationHost?
    var host: NavigationHost? {
        get { hostRef?.livePresenter != nil ? hostRef : nil }
        set { hostRef = newValue }
    }
    weak var owner: RouteController?
    private(set) weak var root: NodeView?
    private(set) var visible = false
    private(set) var covered: [NodeView] = []
    private let mount = PresentationMount()
    private var focusedBeforeChange = false
    private weak var movingAccessibilityFocus: UIView?
    private var topSelectionWaits = false
    private(set) weak var topScrollNode: NodeView?
    var restingIncomingTop: NavigationHost.RestingIncomingTop?

    init(host: NavigationHost, owner: RouteController) {
        self.hostRef = host
        self.owner = owner
        super.init(nibName: nil, bundle: nil)
    }

    required init?(coder: NSCoder) { nil }

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = .systemGroupedBackground
        view.addSubview(mount)
        if let presenter = host?.presenter { mount.relay = MountRelay(presenter, mount: mount) }
    }

    override func viewSafeAreaInsetsDidChange() {
        super.viewSafeAreaInsetsDidChange()
        // Resample the results' band at layout when UIKit moves the title without laying this view out
        view.setNeedsLayout()
    }

    override func viewDidLayoutSubviews() {
        super.viewDidLayoutSubviews()
        if view.window != nil, let nav = navigationController, parent === host?.split?.detail {
            host?.stacks[ObjectIdentifier(nav)]?.laidOutInWindow = true
            if topSelectionWaits {
                let prior = contentScrollView(for: .top)
                registerTopEdge()
                if contentScrollView(for: .top) !== prior { nav.navigationBar.setNeedsLayout() }
            }
        }
        visibilityChanged()
        host?.presenter.owners.publishSearchResults()
    }

    override func viewDidAppear(_ animated: Bool) {
        super.viewDidAppear(animated)
        visibilityChanged()
    }

    override func viewDidDisappear(_ animated: Bool) {
        super.viewDidDisappear(animated)
        visibilityChanged()
    }

    var exposed: Bool {
        guard let owner, let search = owner.search, let host,
              authoredVisible, let view = viewIfLoaded,
              view.window != nil, !view.bounds.isEmpty else { return false }
        if let split = host.split, parent === split.detail {
            // N1's whenever the split is expanded, the list beside it, over it or hidden (LLP 1127.000 D2)
            guard search.open, split.detail.topViewController === self, split.resultsInDetail, host.modalNavigation == nil,
                  !host.presenter.modalHost.inTransition, host.presenter.dialogs.top == nil else { return false }
        } else {
            // Over the list, they show where the list does
            guard host.splitPrimaryExposed, !search.placesResultsInDetail || host.presenter.dialogs.top == nil,
                  search.controller.isActive, search.controller.showsSearchResultsController else { return false }
        }
        return view.isHitTestVisibleInAncestry()
    }

    private func visibilityChanged() {
        if visible != exposed { host?.scheduleSplitProjection() }
    }

    var coversList: Bool { visible && parent !== host?.split?.detail }

    var block: (root: NodeView, view: UIView, block: CGRect, shown: Bool)? {
        guard let root, let owner else { return nil }
        return (root, mount, mount.bounds.isEmpty ? owner.surface.bounds : mount.bounds, visible)
    }

    /// Whether the results hold the session's focus, or nil where nothing holds it, as when a batch removed the result
    /// that held it.
    private var focusInResults: Bool? {
        guard let presenter = host?.presenter else { return nil }
        let holders = [presenter.focusedNode, presenter.keyboardEditor].compactMap { $0 }
        guard !holders.isEmpty else { return nil }
        guard let root else { return false }
        return holders.contains { $0 === root || $0.isDescendant(of: root) }
    }

    /// Whether the focus goes back to the search control as the results go: they hold it, or nothing holds it and they
    /// did when a batch last read it (`readFocus`).
    private var returnsFocus: Bool { focusInResults ?? focusedBeforeChange }

    /// Marks whether the results hold the focus before a batch a projection follows: the projection can bind other
    /// results or hide them (`bind`, `publishVisibility`), and the batch can resign a result's responder as it applies,
    /// before then. While nothing holds the focus the mark stays, so a projection a transition holds still finds it
    /// after later batches.
    func readFocus() {
        guard visible, root != nil, let inResults = focusInResults else { return }
        focusedBeforeChange = inResults
    }

    /// The results root is physically mounted here and keeps its authored parent for input and inheritance.
    func bind(_ next: NodeView?) {
        guard root !== next, let owner, let host else { return }
        let previous = root
        let restoreFocus = returnsFocus
        focusedBeforeChange = false
        root = next
        if let previous {
            let siblings = host.searchChildIDs(of: owner.node)
            if host.presenter.views[previous.id] === previous, let index = siblings.firstIndex(of: previous.id) {
                let parent = owner.node.container
                let following = siblings.dropFirst(index + 1).compactMap { host.presenter.views[$0] }.first { $0.superview === parent }
                if let following { parent.insertSubview(previous, belowSubview: following) }
                else { parent.addSubview(previous) }
                host.presenter.regrid(previous)
            } else {
                previous.removeFromSuperview()
            }
        }
        if let next {
            loadViewIfNeeded()
            mount.addSubview(next)
            host.presenter.regrid(next)
            refit()
        }
        if restoreFocus { owner.search?.returnAccessibilityFocus() }
    }

    func update(_ search: HeaderSearch) {
        let shown = search.controller.isActive && authoredVisible &&
            (!search.placesResultsInDetail || isInSearchContainer(search))
        if search.controller.showsSearchResultsController != shown { search.controller.showsSearchResultsController = shown }
        if search.placesResultsInDetail, let split = host?.split, split.pairedSearch === search, split.needsResultsProjection {
            host?.scheduleSplitProjection()
        }
        visibilityChanged()
    }

    var authoredVisible: Bool {
        root.map { $0.style["display"]?.string != "none" && $0.style["visibility"]?.string != "hidden" } == true
    }

    func isInSearchContainer(_ search: HeaderSearch) -> Bool {
        guard let container = search.resultsContainer else { return true }
        return parent === container
    }

    var isDetached: Bool { parent == nil && navigationController == nil && viewIfLoaded?.superview == nil }

    /// Takes the view out of a stack's wrapper that no longer holds the controller: UIKit leaves it there when the
    /// stack drops the results off screen, and with no parent left nothing else removes it
    func releaseOrphanedView() {
        guard parent == nil, navigationController == nil, transitionCoordinator == nil,
              let view = viewIfLoaded, view.superview != nil, view.window == nil else { return }
        view.removeFromSuperview()
    }

    func rememberAccessibilityFocus() {
        guard UIAccessibility.isVoiceOverRunning, let view = viewIfLoaded,
              let focused = UIAccessibility.focusedElement(using: .notificationVoiceOver) as? UIView,
              focused.isDescendant(of: view) else { return }
        movingAccessibilityFocus = focused
    }

    func moveIntoSearchContainer(_ search: HeaderSearch) -> Bool {
        guard let container = search.resultsContainer, isDetached, container.transitionCoordinator == nil,
              !container.children.contains(where: { $0 === self }) else { return false }
        container.addChild(self)
        view.frame = container.view.bounds
        view.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        container.view.addSubview(view)
        didMove(toParent: container)
        return true
    }

    func leaveSearchContainer(_ search: HeaderSearch) -> Bool {
        guard let container = search.resultsContainer, parent === container else { return true }
        guard transitionCoordinator == nil else { return false }
        rememberAccessibilityFocus()
        willMove(toParent: nil)
        view.removeFromSuperview()
        removeFromParent()
        return true
    }

    /// The detail column's bar shows the results' title (LLP 1127.000 D2), large as a page's level-1 heading is (LLP
    /// 1141.001 D7), which UIKit collapses as the scroller on their top edge scrolls (`registerTopEdge`).
    func prepareDetailBar() {
        if navigationItem.title == nil {
            navigationItem.title = NSLocalizedString("Search Results", comment: "Back landing for a result opened from split search")
            navigationItem.largeTitleDisplayMode = .always
        }
    }

    /// Whether these detail-column results are a large-title root not yet laid out in a window with their stack
    /// (matching `RouteController.waitsForInitialTitleLayout` before iOS 27).
    func waitsForInitialTitleLayout(in nav: UINavigationController?) -> Bool {
        guard let nav, nav.viewControllers.first === self,
              navigationItem.largeTitleDisplayMode == .always, nav.navigationBar.prefersLargeTitles,
              let stack = host?.stacks[ObjectIdentifier(nav)] else { return false }
        return stack.laidOutInWindow ? topSelectionWaits && viewIfLoaded?.window == nil : nav.viewIfLoaded?.window == nil
    }

    /// Selects the scroller the kernel registers on the results' top edge (LLP 1123 rule 4) as the controller's content
    /// scroll view there while they are the detail column's, as a table view controller's own table is: the column's
    /// bar collapses their large title and takes its scroll edge appearance as it scrolls. None where no scroller meets
    /// that edge, as with no results. None over the list either, where the results have no bar of their own: selected
    /// there, UIKit scrolls them to their top as they show again after Back.
    func registerTopEdge() {
        guard let host else { return }
        let presenter = host.presenter
        let inDetail = parent != nil && parent === host.split?.detail
        let node = inDetail ? root.flatMap { presenter.owners.edgeScrollers[$0.id]?.top }.flatMap { presenter.views[$0] } : nil
        if topScrollNode !== node {
            topScrollNode = node
            restingIncomingTop = nil
        }
        let rawScroll = node?.scrollView
        let scroll: UIScrollView?
        if #unavailable(iOS 27.0), let nav = parent as? UINavigationController, inDetail {
            topSelectionWaits = rawScroll != nil && waitsForInitialTitleLayout(in: nav)
            scroll = topSelectionWaits ? nil : rawScroll
        } else {
            topSelectionWaits = false
            scroll = rawScroll
        }
        if contentScrollView(for: .top) !== scroll {
            setContentScrollView(scroll, for: .top)
            presenter.syncScrollsToTop()
        }
    }

    func filterSearchResultsUpdate(_ update: inout OwnerUpdateIOS, view: UIView) {
        host?.filterResultsOwnerUpdate(&update, for: self, view: view)
        if view === mount, let top = update.band?.top, var ordinary = viewIfLoaded?.ordinaryBand {
            ordinary.top = top
            viewIfLoaded?.ordinaryBand = ordinary
        }
    }

    override func didMove(toParent parent: UIViewController?) {
        super.didMove(toParent: parent)
        registerTopEdge()
    }

    /// Publish coverage together with the placed block once UIKit settles.
    func publishVisibility() {
        guard let host, let owner else { return }
        let wasVisible = visible
        visible = exposed
        let inDetail = parent === host.split?.detail
        if !visible {
            covered = root.map { [$0] } ?? []
        } else if !inDetail {
            let header = HeaderShape.bar(of: owner.node)?.header
            covered = host.searchBody(of: owner.node).filter { $0 !== root && $0 !== header }
        } else {
            covered = []
        }
        // The router can still select the detail visit while the results occupy its column.
        if let split = host.split, split.detail.topViewController === self, let retained = split.projectedDetailTop {
            covered.append(retained.node)
        }
        if owner.search?.placesResultsInDetail == true {
            viewIfLoaded?.accessibilityElementsHidden = !visible
            viewIfLoaded?.isUserInteractionEnabled = visible
        }
        if let focused = movingAccessibilityFocus {
            movingAccessibilityFocus = nil
            if visible, focused.window != nil, focused.isDescendant(of: view),
               UIAccessibility.focusedElement(using: .notificationVoiceOver) as? UIView !== focused {
                UIAccessibility.post(notification: .layoutChanged, argument: focused)
            } else if !visible {
                owner.search?.returnAccessibilityFocus()
            }
        }
        if wasVisible && !visible, returnsFocus {
            owner.search?.returnAccessibilityFocus()
        }
        focusedBeforeChange = false
        if wasVisible != visible { host.presenter.syncScrollsToTop() }
    }

    /// The results lie at their allocation: the kernel's content root clears their ordinary band, and D14's writer
    /// insets their scrollers for the keys and the field (LLP 1123, "Paired search").
    func refit() {
        // A hidden results viewport keeps the allocation that owns its scroll position.
        guard let host, let root, let view = viewIfLoaded, exposed else { return }
        let frame = clippedAtSidebar(view.bounds, in: view)
        if mount.frame != frame { mount.frame = frame }
        if !host.presenter.applying { host.presenter.session?.rasters?.takeReadyPixels(under: root) }
    }

    /// `rect`, in `view`, less what a sidebar UIKit shows over the detail covers of it, which UIKit's safe area leaves
    /// out; a hidden sidebar's view keeps its frame and covers nothing.
    private func clippedAtSidebar(_ rect: CGRect, in view: UIView) -> CGRect {
        guard let split = host?.split, parent === split.detail, split.overlaysDetail, let sidebar = split.list.viewIfLoaded else { return rect }
        let overlap = rect.intersection(view.convert(sidebar.bounds, from: sidebar))
        guard !overlap.isEmpty else { return rect }
        if overlap.minX <= rect.minX { return CGRect(x: overlap.maxX, y: rect.minY, width: rect.maxX - overlap.maxX, height: rect.height) }
        if overlap.maxX >= rect.maxX { return CGRect(x: rect.minX, y: rect.minY, width: overlap.minX - rect.minX, height: rect.height) }
        return rect
    }

    /// The results as a D2 owner (LLP 1123, "Paired search"), while UIKit shows them: their root,
    /// this controller, the view their block lies in, its ordinary bottom band and the eligible search field there,
    /// none for a root whose `keyboardAvoidance` is `none`. Where UIKit adds the search field to the results' bottom
    /// safe area (keys down or up), `searchOccupancy(in:ordinaryBottom:)` reads that band directly.
    /// UIKit's band under the results can hold the keys and a toolbar's search field, so the ordinary bottom band is
    /// the receiving container's, the split's detail column holding the results or else the stack of the route that
    /// searches, projected into their allocation. The view's ordinary band, which D14's writer reads
    /// (`UIView.ordinaryBand`), is set here, and taken away while they hide.
    func sampleAsOwner() -> (root: NodeView, controller: UIViewController, view: UIView, bottom: CGFloat, field: CGRect?)? {
        guard visible, let host, let root, let view = viewIfLoaded, view.window != nil else {
            viewIfLoaded?.ordinaryBand = nil
            return nil
        }
        var bottom = mount.safeAreaInsets.bottom
        let inDetail = host.split.map { parent === $0.detail } == true
        let receiving = (inDetail ? host.split?.detail : owner?.navigationController)?.viewIfLoaded
        if let receiving, receiving.window === view.window {
            let foot = receiving.convert(CGPoint(x: receiving.bounds.minX, y: receiving.bounds.maxY - receiving.safeAreaInsets.bottom), to: mount)
            bottom = max(0, mount.bounds.maxY - foot.y)
        }
        var band = view.safeAreaInsets
        band.bottom = max(0, bottom - (mount.convert(mount.bounds, to: view).maxY - view.bounds.maxY))
        view.ordinaryBand = band
        let occupancy = host.searchOccupancy(in: mount, ordinaryBottom: inDetail ? nil : bottom)
        let bar = occupancy?.bar ?? .null
        return (root, self, mount, bottom, bar.isNull || root.props["keyboardAvoidance"] == "none" ? nil : bar)
    }
}

extension NavigationHost {
    var pairedSearch: HeaderSearch? {
        split?.pairedSearch
    }

    func searchChildIDs(of owner: NodeView) -> [UInt32] {
        if let split, split.searchOwner?.node === owner, let children = split.searchState.children { return children }
        return presenter.flats.children(of: owner.id) ?? mountedChildIDs(of: owner)
    }

    func searchBody(of owner: NodeView) -> [NodeView] {
        searchChildIDs(of: owner).compactMap { presenter.views[$0] }
    }

    /// Find the authored results child before projecting the header or asking for the split rule.
    func candidateSearchResult(in owner: RouteController) -> NodeView? {
        let field = HeaderShape.bar(of: owner.node)?.search
        return searchResult(named: field?.props["accessibilityControls"], in: owner.node)
    }

    func searchResult(named controls: String?, in owner: NodeView) -> NodeView? {
        let ids = (controls ?? "").split { $0.isWhitespace }
        guard ids.count == 1, let name = ids.first else { return nil }
        let matches = presenter.carrying("id").filter {
            $0.props["id"] == String(name) && presenter.logicalAncestry(of: $0).contains { $0 === owner }
        }
        guard matches.count == 1, let root = matches.first,
              searchBody(of: owner).contains(where: { $0 === root }),
              ["view", "scroll", "list"].contains(root.kind), root.props["semanticTag"] != "header",
              root.props["navigationKey"] == nil, root.props["popover"] == nil,
              root.props["navigationSplit"] != "placeholder",
              !["dialog", "alertdialog"].contains(root.props["accessibilityRole"] ?? "") else { return nil }
        return root
    }

    func searchOwns(_ node: NodeView, under parent: NodeView) -> Bool {
        guard let results = pairedSearch?.results else { return false }
        return results.root === node && results.owner?.node === parent
    }
}

extension RouteController {
    func flushDeferredSearchHatchIfReady() {
        guard writingSearchControllerDepth == 0, searchPlacementDepth == 0,
              let stack = deferredSearchHatchStack, let flushHost = deferredSearchHatchHost else { return }
        deferredSearchHatchStack = nil
        deferredSearchHatchHost = nil
        flushHost.flushDeferredSearchHatch(for: self, in: stack)
    }

    func withSearchControllerWrite<T>(_ body: () -> T) -> T {
        writingSearchControllerDepth += 1
        defer {
            writingSearchControllerDepth = max(0, writingSearchControllerDepth - 1)
            flushDeferredSearchHatchIfReady()
        }
        return body()
    }

    func detachSearch() {
        guard let search else { return }
        self.search = nil
        search.field = nil
        search.editorBoundsObservation = nil
        search.results?.bind(nil)
        withSearchControllerWrite {
            search.close()
            if navigationItem.searchController === search.controller {
                navigationItem.searchController = nil
            }
        }
    }
}
#endif

extension NavigationHost {
    func mountedChildIDs(of node: NodeView) -> [UInt32] {
        node.container.subviews.compactMap { ($0 as? NodeView)?.id }
    }

    var searchInUseRoute: RouteController? {
        controllers.values.first { c in c.search.map { $0.presenting || $0.editor.isFirstResponder } == true }
    }

    func searchCovered(by stack: [RouteController], pressed: Bool) -> HeaderSearch? {
        guard let route = searchInUseRoute, let search = route.search, let index = stack.firstIndex(of: route) else { return nil }
        if search.paired { return nil }
        if let split, split.settledExpanded {
            return pressed && !stack.elementsEqual(split.shown, by: ===) ? search : nil
        }
        return index < stack.count - 1 ? search : nil
    }

    func settleSearches() {
        for search in controllers.values.compactMap(\.search) { search.settle() }
    }

    #if os(iOS)
    @discardableResult
    func searchField(_ field: NodeView?, in c: RouteController, stack: UIViewController, covered: Bool,
                     resultsOwner: RouteController?,
                     routeLive: @escaping @MainActor () -> Bool,
                     stillCurrent: @escaping @MainActor () -> Bool) -> Bool {
        // A covered route whose search is active and still on top keeps it across the
        // push so dismissing it mid-push does not cancel UIKit's push; once covered
        // (or while inactive or paired), a removed field detaches at once.
        let activeOnTop = covered && (stack as? UINavigationController)?.topViewController === c
        let deferActiveDetach = c.search.map {
            field == nil && !$0.paired && activeOnTop && ($0.controller.isActive || $0.presenting)
        } ?? false
        let needsDetach = c.search.map {
            $0.results?.owner !== resultsOwner || ($0.field !== field && !deferActiveDetach)
        } ?? false
        let needsAttach = field != nil && (c.search == nil || needsDetach)
        let desiredPlacement: UINavigationItem.SearchBarPlacement?
        if #available(iOS 26.0, *), let field {
            desiredPlacement = field.props["searchStyle"] == "minimized" ? .integratedButton : .automatic
        } else {
            desiredPlacement = nil
        }
        let controlsLiveSearch = c.search.map { c.navigationItem.searchController === $0.controller } ?? (c.navigationItem.searchController == nil)
        let needsPlacement = controlsLiveSearch && desiredPlacement.map { c.navigationItem.preferredSearchBarPlacement != $0 } == true
        var enteredPlacement = false
        if needsDetach || needsAttach || needsPlacement {
            // Re-entry while detaching, attaching, or updating search placement defers until the outer search write commits.
            if c.searchPlacementDepth > 0 || c.writingSearchControllerDepth > 0 {
                c.deferredSearchHatchHost = self
                c.deferredSearchHatchStack = stack
                return false
            }
            c.searchPlacementDepth += 1
            enteredPlacement = true
        }
        defer {
            if enteredPlacement {
                c.searchPlacementDepth = max(0, c.searchPlacementDepth - 1)
                c.flushDeferredSearchHatchIfReady()
            }
        }
        var wrote = false
        if needsDetach, let search = c.search {
            wrote = true
            c.detachSearch()
            if !builtTabs.isEmpty { followSearchTab() }
            if routeLive() {
                let transition = search.controller.transitionCoordinator ?? c.navigationController?.transitionCoordinator
                transition?.animate(alongsideTransition: nil) { [weak self, weak presenter = livePresenter, weak c] _ in
                    guard let self, presenter != nil, let c, let nav = c.navigationController else { return }
                    self.showBar(nav, animated: false)
                    self.coversChanged()
                }
            }
            guard stillCurrent() else { return wrote }
        } else if deferActiveDetach {
            c.search?.detachAfterCover = true
        }
        guard let field else { return wrote }
        let search = c.search ?? HeaderSearch(host: self, resultsOwner: resultsOwner,
                                             detailPlacement: field.props["searchResultsPlacement"] == "detail")
        if c.search !== search {
            if #available(iOS 26.0, *), c.navigationItem.searchController == nil {
                let external = !search.paired
                if c.navigationItem.searchBarPlacementAllowsExternalIntegration != external {
                    c.navigationItem.searchBarPlacementAllowsExternalIntegration = external
                    wrote = true
                    guard stillCurrent() else { return wrote }
                }
                if search.paired, !c.navigationItem.searchBarPlacementAllowsToolbarIntegration {
                    c.navigationItem.searchBarPlacementAllowsToolbarIntegration = true
                    wrote = true
                    guard stillCurrent() else { return wrote }
                }
            }
            search.field = field
            c.search = search
            var attachedNow = false
            let hadInitializedPresentationContext = c.initializedSearchPresentationContext
            let savedDefinesPresentationContext = c.definesPresentationContext
            c.withSearchControllerWrite {
                // Preserve any app-owned searchController already installed (for example across
                // bar hide/show or search-field replacement).
                if c.navigationItem.searchController == nil {
                    c.navigationItem.searchController = search.controller
                    wrote = true
                    attachedNow = true
                }
                if c.search !== search, c.navigationItem.searchController === search.controller {
                    c.navigationItem.searchController = nil
                }
            }
            // Set presentation context default once on the route's first successful Exact attachment
            // (even if `.prior` re-entry bumped `prepareEpoch` while unattached), and preserve a
            // hatch-cleared `false` across later search-field replacements where UIKit resets it.
            if attachedNow, c.navigationItem.searchController === search.controller, routeLive() {
                if !hadInitializedPresentationContext {
                    c.initializedSearchPresentationContext = true
                    c.definesPresentationContext = true
                } else if !savedDefinesPresentationContext, c.definesPresentationContext {
                    c.definesPresentationContext = false
                }
            }
            guard c.search === search, stillCurrent() else { return wrote }
        }
        let ownsSearch = c.navigationItem.searchController === search.controller
        #if EXACT_AGENT
        if #available(iOS 26.0, *), search.paired, ownsSearch {
            c.navigationItem.searchBarPlacementBarButtonItem.accessibilityIdentifier = "exact-search-button-\(field.id)"
        }
        #endif
        search.field = field
        search.detachAfterCover = false
        if #available(iOS 26.0, *), ownsSearch, let placement = desiredPlacement {
            if c.navigationItem.preferredSearchBarPlacement != placement {
                c.navigationItem.preferredSearchBarPlacement = placement
                wrote = true
            }
            guard c.search === search, stillCurrent() else { return wrote }
        }
        search.bindResults(in: c, field: field)
        if !builtTabs.isEmpty { followSearchTab() }
        search.scope(c.scoped)
        search.dress()
        search.ink()
        search.setValue(field.props["value"] ?? "")
        if c.search === search, c.navigationItem.searchController === search.controller, stillCurrent() {
            search.item = c.navigationItem
            if !searching(c), search.applyHiding() { wrote = true }
        }
        return wrote
    }

    /// Detaches any covered route's active search whose authored field was removed in the
    /// action that pushed a route over it, once the push covers that route.
    func finishCoveredSearchDetaches(in routes: [UIViewController], nav: UINavigationController,
                                     transition: UIViewControllerTransitionCoordinator?) {
        let pending = routes.dropLast().compactMap { $0 as? RouteController }.filter { $0.search?.detachAfterCover == true }
        guard !pending.isEmpty else { return }
        let finish = { [weak self, weak presenter = livePresenter, weak nav] in
            guard let self, presenter != nil, let nav else { return }
            var detached = false
            for case let route as RouteController in nav.viewControllers.dropLast() where route.search?.detachAfterCover == true {
                route.search?.detachAfterCover = false
                route.detachSearch()
                detached = true
            }
            if detached, !self.builtTabs.isEmpty { self.followSearchTab() }
        }
        if let transition {
            let queued = transition.animate(alongsideTransition: nil) { _ in DispatchQueue.main.async(execute: finish) }
            if !queued { DispatchQueue.main.async(execute: finish) }
        } else {
            finish()
        }
    }
    #endif
}
#endif
