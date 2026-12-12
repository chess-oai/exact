// @ref LLP 1141.002 D2 — Exact's tab container built from `UITab`s
// (`UITabBarController.tabs`, iOS 18), which two presentations need and
// `viewControllers` cannot reach: the app's search tab as a `UISearchTab`
// (LLP 1141.002 D1, D3), and, @ref LLP 1116.004 D1.1, on an iPad the root
// tab bar whose placement the author left unsaid as UIKit's sidebar-adaptable
// bar (`mode = .tabSidebar`): a sidebar in a regular width, the tab bar in a
// compact one, which UIKit switches between. An iPad's bar is built from
// `UITab`s whatever its placement, so a placement that changes switches the
// mode and keeps the container; a phone's only for a search tab. A bar of
// more than five tabs keeps the `viewControllers` path, as do iOS 17, tvOS
// and a phone's bar with no search tab (NavigationTabsIOS.swift): in a
// compact width UIKit lists a sixth tab under More, which Exact follows
// through More's navigation controller, and on the `UITab` path More shows
// a tab's routes but `selectedViewController` names the tab's own emptied
// controller (iPadOS 27, measured), which that following does not handle.
//
// Each `UITab` provides the tab's existing stack (`tabStacks`), so what a
// tab holds and the router's handshake are the same on both paths:
// `shouldSelectTab` asks `mayShow` with the tab's controller, and
// `didSelectTab` is `followUIKit`. UIKit sends `didSelectTab` for a
// selection made in code too (iOS 26 and 27, measured), which `followUIKit`
// takes as the router's own. Tab identity is the panel's `id`; a
// `UISearchTab`'s identifier is UIKit's, so tabs are found by object.
#if os(iOS) || os(tvOS)
import UIKit
import ExactKit

/// A hidden tab bar's UIKit wrappers can remain visible to accessibility.
/// Hide only the wrappers that hold the bar alone.
final class TabController: UITabBarController {
    private weak var hostRef: NavigationHost?
    var host: NavigationHost? {
        get { hostRef?.livePresenter != nil ? hostRef : nil }
        set { hostRef = newValue }
    }
    /// How many of UIKit's changes of these tabs are under way, one within another, how many of their ends are doing what
    /// they left, and how many of those the layout, and what is left (`NavigationHost.whileTabsChange`).
    var changes = 0, ends = 0, layingOut = 0, left = LeftToTabsChange()
    /// The tabs' roots with routes pushed over them, and those routes, as UIKit held them when the innermost change began, with
    /// those it has between stacks from a change around it; and the routes that count as dropped (`moved(root:)`).
    var moving: [(root: RouteController, pushed: [RouteController])] = [], dropped: [RouteController] = []
    private weak var barGroup: UIView?
    private var hidGroup = false
    #if os(iOS)
    /// Ends the editor's carry after UIKit's outermost tab change, even if a nested size-class change armed it.
    var finishEditorMove: (() -> Void)?
    /// Transient hook used while a declining legacy `tabContainer` offer runs to detect UIKit's
    /// first-responder rebase walk during involuntary view removal (`removeFromSuperview`).
    var onFirstResponderRebaseQuery: (() -> Void)?
    /// The search tab whose `automaticallyActivatesSearch` was turned off in place; re-enabling
    /// it on iOS 27's vertical rail replaces the `UISearchTab` rather than toggling back (#3326).
    var searchTabDeactivatedID: ObjectIdentifier?
    let mark = TabMark()
    #endif

    #if os(iOS)
    override var canBecomeFirstResponder: Bool {
        onFirstResponderRebaseQuery?()
        return super.canBecomeFirstResponder
    }
    /// UIKit changes which tabs its bar and More hold within a trait change (LLP 1075.003 §9.16).
    override func traitCollectionDidChange(_ previous: UITraitCollection?) {
        guard let host, host.tabController === self else { return super.traitCollectionDidChange(previous) }
        host.whileTabsChange(self, sizeClassChange: previous.map(hasKnownSizeClassChange) ?? false) {
            super.traitCollectionDidChange(previous)
        }
    }
    #endif

    /// Whether a size class differs from `previous`'s with none of them unspecified, as one is while the container enters
    /// or leaves a window.
    func hasKnownSizeClassChange(from previous: UITraitCollection) -> Bool {
        let now = traitCollection
        guard previous.horizontalSizeClass != now.horizontalSizeClass || previous.verticalSizeClass != now.verticalSizeClass else { return false }
        return [previous.horizontalSizeClass, previous.verticalSizeClass, now.horizontalSizeClass, now.verticalSizeClass]
            .allSatisfy { $0 != .unspecified }
    }

    override func viewDidLayoutSubviews() {
        super.viewDidLayoutSubviews()
        syncBarAccessibility()
        // The accessory's place can move with no change to its size, which its content view's layout would report
        #if os(iOS)
        if #available(iOS 26.0, *) { (bottomAccessory?.contentView as? TabAccessoryContent)?.layoutChanged?() }
        for view in view.subviews where view is BarBadgeOverlay { view.setNeedsLayout() }
        #endif
    }

    func syncBarAccessibility() {
        let hidden: Bool
        if #available(iOS 18.0, tvOS 18.0, *) { hidden = isTabBarHidden } else { hidden = tabBar.isHidden }
        guard hidden else { restoreBarAccessibility(); return }
        // A wrapper with another subview holds what UIKit still shows where the bar was: the accessory, or in a
        // vertical bar (the iPhone Duo) the navigation's Back and bar buttons
        var group: UIView = tabBar
        while let parent = group.superview, parent !== view, parent.subviews.count == 1 { group = parent }
        guard group !== tabBar else { restoreBarAccessibility(); return }
        if barGroup !== group {
            restoreBarAccessibility()
            barGroup = group
        }
        if !group.accessibilityElementsHidden {
            group.accessibilityElementsHidden = true
            hidGroup = true
        }
    }

    private func restoreBarAccessibility() {
        if hidGroup { barGroup?.accessibilityElementsHidden = false }
        barGroup = nil
        hidGroup = false
    }
}

extension NavigationHost {
    /// Whether the root's tabs are built from `UITab`s: on iOS 18 and later,
    /// five or fewer, which no width lists under More, of an iPad, or of a
    /// phone with a search tab.
    func buildsTabs(_ tabs: NavigationTabs) -> Bool {
        #if os(iOS)
        guard #available(iOS 18.0, tvOS 18.0, *), tabs.panels.count <= 5 else { return false }
        return UIDevice.current.userInterfaceIdiom == .pad || Self.searchTab(tabs) != nil
        #else
        return false
        #endif
    }

    /// Whether a tab container presents as a sidebar (`mode == .tabSidebar`),
    /// whose rows draw each tab's name; never on tvOS, which has no mode.
    static func drawsSidebar(_ container: UITabBarController) -> Bool {
        #if os(iOS)
        if #available(iOS 18.0, *) { return container.mode == .tabSidebar }
        #endif
        return false
    }

    /// The app's search tab: the first whose `rel` holds the token `search`,
    /// ASCII case-insensitively (LLP 1141.002 D1, `Kernel::root_tabs`).
    static func searchTab(_ tabs: NavigationTabs) -> Int? {
        tabs.tabs.firstIndex { tab in
            (tab.props["rel"] ?? "").split(whereSeparator: { $0 == " " || $0 == "\t" || $0 == "\n" || $0 == "\r" || $0 == "\u{0C}" })
                .contains { $0.lowercased() == "search" }
        }
    }

    /// Whether the bar adapts to a sidebar (LLP 1116.004 D1.1): an iPad, the
    /// placement unsaid (`unsaid`, the kernel's reading of the layout), and
    /// the bar the platform's, not the authored tablist the agent paints or
    /// one written `appearance: none`.
    func sidebarAdapts(_ tabs: NavigationTabs, unsaid: Bool) -> Bool {
        UIDevice.current.userInterfaceIdiom == .pad && unsaid && !ExactEnv.authoredChrome
            && !(tabs.tablist.wrote("appearance") && tabs.tablist.style["appearance"]?.string == "none")
    }

    /// The tabs for `navs`, the stacks in tab order: a `UISearchTab` for
    /// the search tab, else a `UITab` whose identifier is its panel's unique `id`.
    @available(iOS 18.0, tvOS 18.0, *)
    func makeTabs(_ navs: [UIViewController], _ tabs: NavigationTabs) -> [UITab] {
        let search = Self.searchTab(tabs)
        var usedIDs = Set<String>()
        var searchTab: UISearchTab?
        if let search, navs.indices.contains(search) {
            let searchController = navs[search]
            let made = UISearchTab { _ in searchController }
            usedIDs.insert(made.identifier)
            searchTab = made
        }
        let reservedIDs = Set(zip(tabs.panels, navs).enumerated().compactMap { index, pair -> String? in
            if index == search, searchTab != nil { return nil }
            return pair.0.props["id"] ?? "panel-\(pair.0.id)"
        })
        return zip(tabs.panels, navs).enumerated().map { index, pair in
            let (panel, nav) = pair
            if index == search, let searchTab { return searchTab }
            let id = Self.uniqueTabIdentifier(panel.props["id"] ?? "panel-\(panel.id)", panelID: panel.id,
                                              used: &usedIDs, reserved: reservedIDs)
            return UITab(title: "", image: nil, identifier: id) { _ in nav }
        }
    }

    /// Fill `container` with tabs for `navs`, selecting tab `selected`.
    @available(iOS 18.0, tvOS 18.0, *)
    func buildTabs(_ container: UITabBarController, _ navs: [UIViewController], _ tabs: NavigationTabs, unsaid: Bool, selected: Int) {
        autoreleasepool {
            let made = makeTabs(navs, tabs)
            builtTabs = made
            #if os(iOS)
            // Before the faces, which draw a sidebar's rows by their titles
            container.mode = sidebarAdapts(tabs, unsaid: unsaid) ? .tabSidebar : .tabBar
            #endif
            // Read from the new container, not `tabController`, which is assigned after this build
            let sidebar = Self.drawsSidebar(container)
            // The faces `syncItems` already wrote on each stack's item
            for (index, nav) in navs.enumerated() {
                let face = tabs.tabs.indices.contains(index) ? TabFace(tabs.tabs[index]) : nil
                #if os(iOS)
                nav.tabBarItem.isSpringLoaded = false
                #endif
                let title = face.map { $0.drawnTitle(glyph: nav.tabBarItem.image != nil) } ?? nav.title ?? ""
                writeBuiltTab(index, item: nav.tabBarItem, title: title,
                              accessibilityLabel: face?.accessibilityLabel,
                              sidebar: sidebar, springload: face?.springload ?? false)
            }
            container.setTabs(made, animated: false)
            if made.indices.contains(selected) { container.selectedTab = made[selected] }
        }
        let search = Self.searchTab(tabs)
        presenter.session?.log("navigation: the tabs are UITabs (\(sidebarAdapts(tabs, unsaid: unsaid) ? "a sidebar on a regular width" : "a tab bar")\(search.map { ", tab \($0) the search tab" } ?? ""))")
        // The search tab's form is its root's field's: build its panel now, after this first frame, so the bar knows
        // it before a person can reach it (a panel is otherwise built when its tab is first selected)
        if let search, search != selected, tabs.panels.indices.contains(search) {
            let panel = tabs.panels[search].id
            presenter.afterBatch { [weak self, weak presenter = livePresenter] in
                guard let self, let presenter, logicalChildren[panel]?.isEmpty != false, tabPanels.contains(panel) else { return }
                presenter.session?.buildTabs([panel])
            }
        }
    }

    /// Whether Exact's container currently uses the iOS 18+ `UITab` path, including while
    /// `builtTabs` are transiently released during cold-launch `tabContainer` handoff.
    var usesBuiltTabs: Bool { !builtTabs.isEmpty || tabHandoff.detachedBuiltSearch != nil }

    /// Whether the tabs as built differ from what the root's tabs now ask
    /// for: the path, or the search tab (`reshape`).
    func builtTabsChanged(_ p: Projection) -> Bool {
        guard tabController != nil, tabOwner === tabController, let tabs = p.tabs else { return false }
        let wanted = buildsTabs(tabs)
        let currentSearch = tabHandoff.detachedBuiltSearch ?? builtSearch
        return wanted != usesBuiltTabs || wanted && currentSearch != Self.searchTab(tabs)
    }

    /// An iPad's bar as its placement now is (each batch): the sidebar while
    /// it is unsaid, the tab bar once the author places or draws it.
    func followSidebar(_ p: Projection) {
        #if os(iOS)
        guard #available(iOS 18.0, tvOS 18.0, *), !builtTabs.isEmpty, UIDevice.current.userInterfaceIdiom == .pad, let container = tabController,
              tabOwner === container, let tabs = p.tabs, let kernel = presenter.rootTabs[p.root.id] else { return }
        let mode: UITabBarController.Mode = sidebarAdapts(tabs, unsaid: kernel.unsaid) ? .tabSidebar : .tabBar
        guard container.mode != mode else { return }
        container.mode = mode
        // The titles the new presentation shows: a sidebar draws each tab's name as its row.
        // The stacks are looked up in authored order, not UIKit's `tabControllers` order.
        for index in tabs.panels.indices where tabs.tabs.indices.contains(index) {
            guard let item = tabStacks[tabs.panels[index].id]?.tabBarItem else { continue }
            let face = TabFace(tabs.tabs[index])
            writeBuiltTab(index, item: item, title: face.drawnTitle(glyph: item.image != nil),
                          accessibilityLabel: face.accessibilityLabel,
                          sidebar: mode == .tabSidebar, springload: face.springload)
        }
        presenter.session?.log("navigation: the tabs are \(mode == .tabSidebar ? "a sidebar on a regular width" : "a tab bar") now")
        #endif
    }

    /// The built search tab's index.
    var builtSearch: Int? {
        guard #available(iOS 18.0, tvOS 18.0, *) else { return nil }
        return builtTabs.firstIndex { $0 is UISearchTab }
    }

    /// The tab whose `UITab` is `tab`.
    func tabIndex(ofTab tab: AnyObject) -> Int? { builtTabs.firstIndex { $0 === tab } }

    /// Tab `index`'s controller for UIKit's `tab`: its own stack, or for a
    /// tab not Exact's (UIKit's More) the controller UIKit gives it.
    @available(iOS 18.0, tvOS 18.0, *)
    func controller(ofTab tab: UITab) -> UIViewController? {
        tabIndex(ofTab: tab).flatMap(tabStack) ?? tab.viewController
    }

    /// Snapshot of Exact's `UITab`s taken before releasing them for `askTabContainer` so a declined
    /// handoff restores `tabs`-hatch configuration, order, selection, compact order, and prominent tab state.
    struct BuiltTabsState {
        let tabs: [Any]
        let selectedIndex: Int?
        let selectedIdentifier: String?
        let displayIndices: [Int]
        let displayOrder: [String]
        let compactIdentifiers: [String]?
        let prominentIdentifier: String?
    }

    struct DeclinedTabSnapshot {
        let viewControllers: [UIViewController]?
        let customizableViewControllers: [UIViewController]?
        let restoreCustomizable: Bool
        let moreTabBarItem: UITabBarItem?
        weak var selected: UIViewController?
        let selectedWasMounted: Bool
        let wasInMoreList: Bool
        let preAskRouterTab: Int
        let preAskTabItems: [String]
        weak var firstResponder: UIResponder?
        let builtState: BuiltTabsState?
    }

    /// Swap in a disposable placeholder `UITab` before calling `setTabs([])`. Measured on iOS 27.2:
    /// `setTabs([])` alone leaves the previously selected tab's stack retained inside UIKit's
    /// selection state until replaced by another tab, keeping `UIViewController.tab` non-nil and
    /// triggering `"UIViewController cannot be shared between multiple UITab"` on handoff.
    /// Remove once `setTabs([])` releases the selected tab synchronously in UIKit.
    @available(iOS 18.0, tvOS 18.0, *)
    static func clearTabsWithPlaceholder(_ container: UITabBarController) {
        let placeholder = UITab(title: "", image: nil, identifier: "exact.handoff") { _ in UIViewController() }
        container.setTabs([placeholder], animated: false)
        if container.tabs.count == 1, container.tabs[0] === placeholder {
            container.selectedTab = placeholder
            if container.tabs.count == 1, container.tabs[0] === placeholder {
                container.setTabs([], animated: false)
                return
            }
        }
        if container.tabs.contains(where: { $0 === placeholder }) {
            let savedSelected = container.selectedTab
            let remaining = container.tabs.filter { $0 !== placeholder }
            container.setTabs(remaining, animated: false)
            if container.selectedTab == nil || container.selectedTab === placeholder,
               let savedSelected, savedSelected !== placeholder,
               container.tabs.contains(where: { $0 === savedSelected }) {
                container.selectedTab = savedSelected
            }
        }
    }

    /// Empty Exact's retiring `TabController` without firing delegate callbacks or synthetic selection presses.
    func clearExactTabController(_ container: UITabBarController) {
        UIView.performWithoutAnimation {
            withMutedTabProxy {
                if #available(iOS 18.0, tvOS 18.0, *), !container.tabs.isEmpty {
                    Self.clearTabsWithPlaceholder(container)
                } else {
                    if container.viewControllers?.isEmpty == false
                        || container.tabBar.items?.isEmpty == false
                        || container.tabBar.selectedItem != nil {
                        container.setViewControllers([UIViewController()], animated: false)
                        container.tabBar.setNeedsLayout()
                        container.tabBar.layoutIfNeeded()
                        container.setViewControllers([], animated: false)
                        container.tabBar.setNeedsLayout()
                        container.tabBar.layoutIfNeeded()
                    }
                }
            }
        }
    }

    /// Restore Exact's tab bar controller after `tabContainer` returned `nil`.
    func restoreAfterDeclinedTabContainer(_ container: UITabBarController, tabs: NavigationTabs,
                                          snapshot: DeclinedTabSnapshot, expectedGen: UInt64,
                                          callbackResponder: UIResponder? = nil,
                                          restoreSnapshotResponder: Bool = true,
                                          keptUnpinnedNavs: [UINavigationController] = [],
                                          keptReplacements: [ObjectIdentifier: UIViewController] = [:]) {
        var navs = tabPanels.compactMap { tabStacks[$0] }
        if let builtState = snapshot.builtState {
            restoreBuiltTabs(container, navs, tabs: tabs, snapshot: snapshot, state: builtState,
                             expectedGen: expectedGen, callbackResponder: callbackResponder,
                             keptUnpinnedNavs: keptUnpinnedNavs, keptReplacements: keptReplacements)
            return
        }
        var unpinnedForeign = !keptReplacements.isEmpty
        var replacements = keptReplacements
        var unpinnedNewNavs = keptUnpinnedNavs
        if #available(iOS 18.0, tvOS 18.0, *), navs.contains(where: { $0.tab != nil }) {
            detachForeignTabAssociations(navs, excluding: container)
            guard tabHandoff.generation == expectedGen, tabController === container else { return }
            for (index, (panel, nav)) in zip(tabPanels, navs).enumerated() where nav.tab != nil {
                #if os(iOS)
                if let more, moreTab == index, let oldNav = nav as? UINavigationController {
                    setRoutes(more.stackRoutes.compactMap { $0 as? RouteController }, in: oldNav)
                    guard tabHandoff.generation == expectedGen, tabController === container else { return }
                }
                #endif
                guard let entry = unpinSingleStack(panel: panel, old: nav, expectedGen: expectedGen) else {
                    if tabHandoff.generation != expectedGen || tabController !== container { return }
                    continue
                }
                retireUnpinnedOriginal(entry)
                guard tabHandoff.generation == expectedGen, tabController === container else { return }
                replacements[ObjectIdentifier(nav)] = entry.replacement
                unpinnedNewNavs.append(contentsOf: entry.replacementNavs)
                unpinnedForeign = true
            }
            if unpinnedForeign { navs = tabPanels.compactMap { tabStacks[$0] } }
        }
        let translatedOrder = snapshot.viewControllers?.map { replacements[ObjectIdentifier($0)] ?? $0 }
        let order: [UIViewController]
        if let translatedOrder, translatedOrder.count == navs.count,
           Set(translatedOrder.map(ObjectIdentifier.init)) == Set(navs.map(ObjectIdentifier.init)) {
            order = translatedOrder
        } else {
            order = navs
        }
        let restoredSelected = snapshot.selected.map { replacements[ObjectIdentifier($0)] ?? $0 }
        let routerMoved = routerTab != snapshot.preAskRouterTab
        let expectedVisible: UIViewController?
        if routerMoved {
            #if os(iOS)
            expectedVisible = moreTab == routerTab ? container.moreNavigationController
                : (navs.indices.contains(routerTab) ? navs[routerTab] : nil)
            #else
            expectedVisible = navs.indices.contains(routerTab) ? navs[routerTab] : nil
            #endif
        } else {
            expectedVisible = restoredSelected
        }
        let selectedDetached = (routerMoved || snapshot.selectedWasMounted)
            && expectedVisible?.viewIfLoaded?.isDescendant(of: container.view) != true
        if selectedDetached || unpinnedForeign || container.viewControllers?.count != order.count || navs.contains(where: { !isHeldByExact($0, in: container) }) {
            detachStolenStacks(navs, in: container)
            guard tabHandoff.generation == expectedGen, tabController === container else { return }
            var reboundItems = order.compactMap(\.tabBarItem)
            #if os(iOS)
            let savedMoreItem: UITabBarItem? = ((container.viewControllers?.count ?? 0) > 5
                ? container.moreNavigationController.tabBarItem : nil) ?? snapshot.moreTabBarItem
            if let savedMoreItem { reboundItems.append(savedMoreItem) }
            #endif
            Self.withReboundTabBarItems(reboundItems) {
                withMutedTabProxy {
                    // Measured on iOS 27.2: setting `setViewControllers(order)` directly when `order`
                    // equals `container.viewControllers` is a UIKit no-op that leaves a stolen selected
                    // stack's view unmounted; cycling through a placeholder forces UIKit to re-add it.
                    // Remove once UIKit re-embeds detached views on identical `setViewControllers`.
                    container.setViewControllers([UIViewController()], animated: false)
                    guard tabHandoff.generation == expectedGen, tabController === container else {
                        detachStacks(order, inside: container)
                        return
                    }
                    container.setViewControllers(order, animated: false)
                    guard tabHandoff.generation == expectedGen, tabController === container else {
                        detachStacks(order, inside: container)
                        return
                    }
                    #if os(iOS)
                    if snapshot.restoreCustomizable {
                        container.customizableViewControllers = snapshot.customizableViewControllers?.map {
                            replacements[ObjectIdentifier($0)] ?? $0
                        }
                    }
                    if order.count > 5 {
                        if let savedMoreItem {
                            container.moreNavigationController.tabBarItem = savedMoreItem
                            container.tabBar.setNeedsLayout()
                            container.tabBar.layoutIfNeeded()
                        }
                        let oldMore = adoptedMore
                        adoptMore(container.moreNavigationController)
                        if primaryNavigation === oldMore {
                            primaryNavigation = (routesStack(routerTab) ?? tabStack(routerTab)) as? UINavigationController
                        }
                    }
                    if routerMoved, navs.indices.contains(routerTab) {
                        container.selectedViewController = moreTab == routerTab ? container.moreNavigationController : navs[routerTab]
                    } else if snapshot.wasInMoreList {
                        container.selectedViewController = container.moreNavigationController
                    } else if let selected = restoredSelected, order.contains(where: { $0 === selected }) {
                        container.selectedViewController = selected
                    } else if navs.indices.contains(routerTab) {
                        container.selectedViewController = navs[routerTab]
                    }
                    let targetForMore = routerMoved && navs.indices.contains(routerTab) ? navs[routerTab] : restoredSelected
                    if order.count > 5,
                       snapshot.wasInMoreList || moreTab != nil
                           || order.firstIndex(where: { $0 === targetForMore }).map({ $0 >= 4 }) == true {
                        syncNextTurn()
                    }
                    #else
                    if routerMoved, navs.indices.contains(routerTab) {
                        container.selectedViewController = navs[routerTab]
                    } else if let selected = restoredSelected, order.contains(where: { $0 === selected }) {
                        container.selectedViewController = selected
                    } else if navs.indices.contains(routerTab) {
                        container.selectedViewController = navs[routerTab]
                    }
                    #endif
                }
                guard tabHandoff.generation == expectedGen, tabController === container else { return }
                container.viewIfLoaded?.layoutIfNeeded()
            }
            guard tabHandoff.generation == expectedGen, tabController === container else { return }
            let responderToRestore = callbackResponder ?? (restoreSnapshotResponder ? snapshot.firstResponder : nil)
            if let responder = responderToRestore, !responder.isFirstResponder,
               Self.responderWindow(responder) != nil, responder.canBecomeFirstResponder,
               callbackResponder != nil || Self.responderIsDescendant(responder, of: container.view) {
                responder.becomeFirstResponder()
            }
        } else {
            // Even when containment was untouched, a declining offer may have laid out an item in
            // a temporary standalone `UITabBar` that has since deallocated; reclaim items into
            // `container.tabBar` without `setViewControllers` so there are zero window leaves.
            Self.reclaimTabBarItems(order, in: container)
            #if os(iOS)
            Self.reclaimMoreTabBarItem(in: container)
            #endif
        }
        if !replayingHatches {
            for newNav in unpinnedNewNavs {
                guard tabHandoff.generation == expectedGen, tabController === container else { break }
                prepareUnpinnedNav(newNav)
            }
        }
    }

    /// Detach any stolen `UITab`s from foreign `UITabBarController`s inside an autoreleasepool so
    /// UIKit releases `UIViewController.tab` before Exact restores its own `UITab`s.
    func detachForeignTabAssociations(_ navs: [UIViewController], excluding container: UITabBarController?,
                                      keeping preserved: [AnyObject] = []) {
        guard #available(iOS 18.0, tvOS 18.0, *) else { return }
        autoreleasepool {
            var foreignControllers: [UITabBarController] = []
            var stolenTabs: [UITab] = []
            for nav in navs {
                guard let foreignTab = nav.tab, !preserved.contains(where: { $0 === foreignTab }) else { continue }
                stolenTabs.append(foreignTab)
                if let foreignTBC = foreignTab.tabBarController, foreignTBC !== container,
                   !foreignControllers.contains(where: { $0 === foreignTBC }) {
                    foreignControllers.append(foreignTBC)
                }
            }
            func canRemove(_ tab: UITab) -> Bool {
                guard stolenTabs.contains(where: { $0 === tab }) else { return false }
                if let group = tab as? UITabGroup {
                    return group.children.allSatisfy(canRemove)
                }
                return true
            }
            func containsRemovable(_ tabs: [UITab]) -> Bool {
                tabs.contains { tab in
                    canRemove(tab) || ((tab as? UITabGroup).map { containsRemovable($0.children) } ?? false)
                }
            }
            func pruneGroups(in tabs: [UITab]) {
                for tab in tabs where !canRemove(tab) {
                    guard let group = tab as? UITabGroup, containsRemovable(group.children) else { continue }
                    pruneGroups(in: group.children)
                    let liveChildren = group.children
                    let remaining = liveChildren.filter { !canRemove($0) }
                    if remaining.count != liveChildren.count {
                        group.children = remaining
                    }
                }
            }
            for foreignTBC in foreignControllers {
                guard containsRemovable(foreignTBC.tabs) else { continue }
                pruneGroups(in: foreignTBC.tabs)
                let liveTabs = foreignTBC.tabs
                let liveRemaining = liveTabs.filter { !canRemove($0) }
                if liveRemaining.isEmpty {
                    Self.clearTabsWithPlaceholder(foreignTBC)
                } else {
                    if liveRemaining.count != liveTabs.count {
                        foreignTBC.setTabs(liveRemaining, animated: false)
                    }
                    if let selected = foreignTBC.selectedTab, canRemove(selected) {
                        foreignTBC.selectedTab = foreignTBC.tabs.first
                    }
                }
            }
        }
    }

    /// Release Exact's `UITab`s before calling `askTabContainer` so an app container that calls
    /// `setTabs(...)` synchronously with the offered stacks does not hit UIKit's
    /// "UIViewController cannot be shared between multiple UITab" exception. Apple Swift
    /// `ExactModule` subclasses advertise `hatches.tabContainer` in their roster (while keeping ABI 4
    /// slot 152 populated for older hosts), so modules that inherit the default `nil` skip this cycle.
    func detachBuiltTabsForHandoff(_ container: UITabBarController) -> BuiltTabsState? {
        guard #available(iOS 18.0, tvOS 18.0, *), !builtTabs.isEmpty else { return nil }
        // Drain Exact's `UITab` instances inside one pool so UIKit releases each stack's
        // `UIViewController.tab` association before app code runs `setTabs(...)`.
        return autoreleasepool {
            let existing = builtTabs.compactMap { $0 as? UITab }
            guard !existing.isEmpty else { return nil }
            let searchIndex = builtSearch
            var prominent: String?
            #if os(iOS)
            if #available(iOS 27.0, *) { prominent = container.prominentTabIdentifier }
            #endif
            let selectedTab = container.selectedTab
            let state = BuiltTabsState(
                tabs: existing.map(BuiltTabSnapshot.init),
                selectedIndex: selectedTab.flatMap { sel in existing.firstIndex { $0 === sel } },
                selectedIdentifier: selectedTab?.identifier,
                displayIndices: container.tabs.compactMap { tab in existing.firstIndex { $0 === tab } },
                displayOrder: container.tabs.map(\.identifier),
                compactIdentifiers: container.compactTabIdentifiers,
                prominentIdentifier: prominent
            )
            tabHandoff.detachedBuiltSearch = .some(searchIndex)
            builtTabs = []
            UIView.performWithoutAnimation {
                withMutedTabProxy {
                    Self.clearTabsWithPlaceholder(container)
                }
            }
            return state
        }
    }

    /// Restore Exact's `UITab`s after `askTabContainer` returned `nil`, preserving any `tabs` hatch
    /// configuration, display order, compact order, selection, and prominent tab identifier. Reuses
    /// only Exact's own still-retained `UITab`s when unparented and controller-compatible, and unpins
    /// any stack still bound to a foreign retained `UITab` so Exact never adopts foreign identifiers
    /// or shares a controller across two `UITab`s.
    func restoreBuiltTabs(_ container: UITabBarController, _ navs: [UIViewController], tabs: NavigationTabs,
                          snapshot: DeclinedTabSnapshot, state: BuiltTabsState, expectedGen: UInt64,
                          callbackResponder: UIResponder? = nil,
                          keptUnpinnedNavs: [UINavigationController] = [],
                          keptReplacements: [ObjectIdentifier: UIViewController] = [:]) {
        defer {
            if tabHandoff.generation == expectedGen {
                tabHandoff.detachedBuiltSearch = nil
            }
        }
        guard #available(iOS 18.0, tvOS 18.0, *) else { return }
        let snapshots = state.tabs.compactMap { $0 as? BuiltTabSnapshot }
        let keptTabs: [AnyObject] = snapshots.compactMap(\.existing)
        detachForeignTabAssociations(navs, excluding: container, keeping: keptTabs)
        guard tabHandoff.generation == expectedGen, tabController === container else { return }
        // Leave stacks still pinned to a foreign `UITabBarController` (either a kept Exact `UITab`
        // or a preserved foreign `UITabGroup` holding unrelated tabs) parented there; lines below
        // unpin them into fresh stacks without breaking that controller.
        let toDetach = navs.filter { nav in
            guard let tab = nav.tab, let foreignTBC = tab.tabBarController, foreignTBC !== container else { return true }
            return false
        }
        let stolen = toDetach.contains { $0.parent != nil || $0.viewIfLoaded?.superview != nil }
        if stolen {
            detachStolenStacks(toDetach, in: container)
            guard tabHandoff.generation == expectedGen, tabController === container else { return }
        }
        let search = Self.searchTab(tabs)
        var missingSnapshotIndices: [Int] = []
        var unpinnedNewNavs = keptUnpinnedNavs
        var made: [UITab] = []
        made.reserveCapacity(tabs.panels.count)
        var usedIDs = Set<String>()
        var reusable: [Int: UITab] = [:]
        // Pre-reserve UISearchTab's fixed identifier and any reusable retained UITabs' identifiers
        // before allocating ordinary rebuilt identifiers so no earlier tab can steal a fixed ID.
        if let search, tabs.panels.indices.contains(search) {
            if snapshots.indices.contains(search), let existingSearch = snapshots[search].existing as? UISearchTab {
                usedIDs.insert(existingSearch.identifier)
            } else {
                usedIDs.insert(UISearchTab(viewControllerProvider: nil).identifier)
            }
        }
        for (index, (_, nav)) in zip(tabs.panels, navs).enumerated() {
            guard snapshots.indices.contains(index), let reused = snapshots[index].existing,
                  reused.parent == nil,
                  reused.tabBarController == nil || reused.tabBarController === container,
                  nav.tab == nil || nav.tab === reused else { continue }
            if index == search {
                guard reused is UISearchTab, reused.viewController === nav else { continue }
                reusable[index] = reused
            } else if !usedIDs.contains(reused.identifier), reused.viewController === nav {
                usedIDs.insert(reused.identifier)
                reusable[index] = reused
            }
        }
        let rawIDs = tabs.panels.enumerated().map { index, panel in
            snapshots.indices.contains(index) ? snapshots[index].identifier : (panel.props["id"] ?? "panel-\(panel.id)")
        }
        for (index, (panel, initialNav)) in zip(tabs.panels, navs).enumerated() {
            var nav = initialNav
            if let reused = reusable[index] {
                // Keep live app mutations made on a retained `UITab` during the offer rather than overwriting them.
                made.append(reused)
                continue
            }
            let alreadyReplaced = keptReplacements.values.contains(where: { $0 === nav })
            let existingPinned = !alreadyReplaced && snapshots.indices.contains(index) && snapshots[index].existing != nil
            if nav.tab != nil || existingPinned {
                guard let entry = unpinSingleStack(panel: panel.id, old: nav, expectedGen: expectedGen) else {
                    if tabHandoff.generation != expectedGen || tabController !== container { return }
                    continue
                }
                retireUnpinnedOriginal(entry)
                guard tabHandoff.generation == expectedGen, tabController === container else { return }
                unpinnedNewNavs.append(contentsOf: entry.replacementNavs)
                nav = entry.replacement
            }
            let rawID = rawIDs[index]
            let tab: UITab
            if index == search {
                let searchTab = UISearchTab { _ in nav }
                usedIDs.insert(searchTab.identifier)
                tab = searchTab
            } else {
                let reserved = Set(rawIDs.dropFirst(index + 1))
                let identifier = Self.uniqueTabIdentifier(rawID, panelID: panel.id, used: &usedIDs, reserved: reserved)
                tab = UITab(title: "", image: nil, identifier: identifier) { _ in nav }
            }
            if snapshots.indices.contains(index) {
                snapshots[index].apply(to: tab)
            } else {
                missingSnapshotIndices.append(index)
            }
            made.append(tab)
        }
        guard tabHandoff.generation == expectedGen, tabController === container, presenter.session != nil else { return }
        guard made.count == tabs.panels.count else { syncNextTurn(); return }
        let restoredItems = tabs.panels.compactMap { tabStacks[$0.id]?.tabBarItem }
        Self.rebindRetiredTabBarItems(restoredItems)
        guard tabHandoff.generation == expectedGen, tabController === container, presenter.session != nil else { return }
        builtTabs = made
        tabHandoff.detachedBuiltSearch = nil
        let byID = Dictionary(made.map { ($0.identifier, $0) }, uniquingKeysWith: { first, _ in first })
        let finalTabs: [UITab]
        if state.displayIndices.count == made.count,
           Set(state.displayIndices).count == made.count,
           state.displayIndices.allSatisfy({ made.indices.contains($0) }) {
            finalTabs = state.displayIndices.map { made[$0] }
        } else {
            let ordered = state.displayOrder.compactMap { byID[$0] }
            finalTabs = byID.count == made.count && ordered.count == made.count
                && Set(ordered.map(ObjectIdentifier.init)).count == made.count ? ordered : made
        }
        let changedFaceIndices = tabItems.indices.filter {
            !snapshot.preAskTabItems.indices.contains($0) || snapshot.preAskTabItems[$0] != tabItems[$0]
        }
        let refreshIndices = Set(missingSnapshotIndices).union(changedFaceIndices)
        let routerMoved = routerTab != snapshot.preAskRouterTab
        for index in refreshIndices.sorted() where tabs.panels.indices.contains(index) {
            guard let nav = tabStacks[tabs.panels[index].id] else { continue }
            let face = tabs.tabs.indices.contains(index) ? TabFace(tabs.tabs[index]) : nil
            #if os(iOS)
            nav.tabBarItem.isSpringLoaded = false
            #endif
            let title = face.map { $0.drawnTitle(glyph: nav.tabBarItem.image != nil) } ?? nav.title ?? ""
            writeBuiltTab(index, item: nav.tabBarItem, title: title,
                          accessibilityLabel: face?.accessibilityLabel,
                          sidebar: tabController.map(Self.drawsSidebar) ?? false,
                          springload: face?.springload ?? false)
        }
        UIView.performWithoutAnimation {
            withMutedTabProxy {
                container.setTabs(finalTabs, animated: false)
                guard tabHandoff.generation == expectedGen, tabController === container, presenter.session != nil else { return }
                container.compactTabIdentifiers = state.compactIdentifiers
                if routerMoved, made.indices.contains(routerTab) {
                    container.selectedTab = made[routerTab]
                } else if let idx = state.selectedIndex, made.indices.contains(idx) {
                    container.selectedTab = made[idx]
                } else if byID.count == made.count, let id = state.selectedIdentifier, let chosen = byID[id] {
                    container.selectedTab = chosen
                } else if made.indices.contains(routerTab) {
                    container.selectedTab = made[routerTab]
                }
                #if os(iOS)
                if #available(iOS 27.0, *) { container.prominentTabIdentifier = state.prominentIdentifier }
                #endif
            }
        }
        guard tabHandoff.generation == expectedGen, tabController === container, presenter.session != nil else { return }
        container.viewIfLoaded?.layoutIfNeeded()
        guard tabHandoff.generation == expectedGen, tabController === container, presenter.session != nil else { return }
        let responderToRestore = callbackResponder ?? snapshot.firstResponder
        if let responder = responderToRestore, !responder.isFirstResponder,
           Self.responderWindow(responder) != nil, responder.canBecomeFirstResponder,
           callbackResponder != nil || Self.responderIsDescendant(responder, of: container.view) {
            responder.becomeFirstResponder()
        }
        #if os(iOS)
        refollowTabBarWish()
        if !builtTabs.isEmpty { followSearchTab() }
        #endif
        if !replayingHatches {
            for newNav in unpinnedNewNavs {
                guard tabHandoff.generation == expectedGen, tabController === container else { break }
                prepareUnpinnedNav(newNav)
            }
        }
    }

    /// What tab `index` shows of its face on its `UITab`: the title, the
    /// image (both states), the badge and enablement as its item has them,
    /// and its test id. A search tab with no symbol or label has UIKit's
    /// magnifying glass and "Search" (LLP 1141.002 D1), again once the
    /// author's are gone: those of a search tab nobody has customized.
    func writeBuiltTab(_ index: Int, item: UITabBarItem, title: String, accessibilityLabel: String? = nil,
                       sidebar: Bool, springload: Bool = false) {
        guard #available(iOS 18.0, tvOS 18.0, *), builtTabs.indices.contains(index), let tab = builtTabs[index] as? UITab else { return }
        let platform = tab is UISearchTab && (title.isEmpty || item.image == nil) ? UISearchTab(viewControllerProvider: nil) : nil
        let wanted = Self.builtTabTitle(title, accessibilityLabel: accessibilityLabel,
                                        sidebar: sidebar, platform: platform?.title)
        if tab.title != wanted { tab.title = wanted }
        // An image-only tab speaks the name `aria-label` gives it; its bar item draws no title.
        if tab.accessibilityLabel != accessibilityLabel { tab.accessibilityLabel = accessibilityLabel }
        tab.image = item.image ?? platform?.image
        // A face's own selected picture wins; a search tab nobody customized keeps UIKit's.
        if #available(iOS 26.1, tvOS 26.1, *) { tab.selectedImage = item.selectedImage ?? (item.image == nil ? platform?.selectedImage : nil) }
        if tab.badgeValue != item.badgeValue { tab.badgeValue = item.badgeValue }
        if #available(iOS 18.4, tvOS 18.4, *), tab.isEnabled != item.isEnabled { tab.isEnabled = item.isEnabled }
        #if os(iOS)
        if tab.isSpringLoaded != springload { tab.isSpringLoaded = springload }
        #endif
        tab.accessibilityIdentifier = item.accessibilityIdentifier
    }

    /// The title a built `UITab` carries. A tab bar centres an image-only tab's glyph and
    /// draws no title; a sidebar draws the tab's title as its row's text, so there an
    /// image-only tab keeps the name `aria-label` gives it. A search tab nobody named
    /// takes UIKit's own title, and its magnifying glass.
    static func builtTabTitle(_ title: String, accessibilityLabel: String?, sidebar: Bool, platform: String?) -> String {
        guard title.isEmpty else { return title }
        guard let accessibilityLabel else { return platform ?? title }
        return sidebar ? accessibilityLabel : title
    }

    /// Whether the app's tab bar delegate declines a tap on `controller`'s
    /// tab, asked as UIKit asks it: by its `UITab` on a bar built from them.
    func appDeclinesTab(_ tabs: UITabBarController, _ controller: UIViewController) -> Bool {
        if #available(iOS 18.0, tvOS 18.0, *), let index = tabIndex(of: controller), builtTabs.indices.contains(index), let tab = builtTabs[index] as? UITab {
            return tabProxy?.app?.tabBarController?(tabs, shouldSelectTab: tab) == false
        }
        return tabProxy?.app?.tabBarController?(tabs, shouldSelect: controller) == false
    }

    /// UIKit's `didSelect` for a tap on the tab it shows, which selects
    /// nothing in code, sent through the delegate Exact keeps as a tap sends
    /// it: by `UITab` on a bar built from them.
    func sendReselect(_ tabs: UITabBarController, _ controller: UIViewController) {
        if #available(iOS 18.0, tvOS 18.0, *), let index = tabIndex(of: controller), builtTabs.indices.contains(index), let tab = builtTabs[index] as? UITab {
            return tabProxy?.tabBarController(tabs, didSelectTab: tab, previousTab: tab) ?? ()
        }
        tabProxy?.tabBarController(tabs, didSelect: controller)
    }

    /// The search tab activates its field on selection when its root route's
    /// header field says `autofocus` (LLP 1141.002 D3), and so stands apart
    /// at the bar's trailing end (iOS 26, measured); unsaid, it is a tab
    /// among the others, as UIKit's default is.
    func followSearchTab() {
        #if os(iOS)
        guard #available(iOS 26.0, *), let index = builtSearch,
              let root = (tabSplits[tabPanels[index]]?.list ?? routesStack(index))?.stackRoutes.first as? RouteController else { return }
        // A built root with no field, or one that lost it, is a landing page
        let activates = root.search?.field?.props["autofocus"].map { $0 != "false" } ?? false
        let state: (tabID: ObjectIdentifier, needsUpdate: Bool)? = {
            guard let tab = builtTabs[index] as? UISearchTab else { return nil }
            return (ObjectIdentifier(tab), tab.automaticallyActivatesSearch != activates)
        }()
        guard let state, state.needsUpdate else { return }
        // Measured on iOS 27.2 (iPhone Duo vertical rail, #3326): toggling
        // `automaticallyActivatesSearch` true -> false -> true on the same
        // `UISearchTab` raises UIKit's `NSInternalInconsistencyException`
        // ("View has already been loaned out"). Only replace the `UISearchTab`
        // when re-enabling after it was turned off in place; initial enable and
        // turning off stay in place and keep the `UISearchTab` identity.
        if #available(iOS 27.0, *), activates, let container = tabController as? TabController,
           tabOwner === container, container.searchTabDeactivatedID == state.tabID {
            if replaceSearchTab(in: container, at: index, activates: activates) {
                presenter.session?.log("navigation: the search tab activates its field when selected")
                return
            }
        }
        guard let tab = builtTabs[index] as? UISearchTab else { return }
        tab.automaticallyActivatesSearch = activates
        if let container = tabController as? TabController, tabOwner === container {
            container.searchTabDeactivatedID = activates ? nil : state.tabID
        }
        presenter.session?.log("navigation: the search tab \(activates ? "activates its field when selected" : "is a landing page")")
        #endif
    }

    #if os(iOS)
    /// Rebuild the search `UISearchTab` with `automaticallyActivatesSearch = activates`
    /// so iOS 27's rail never re-loans a previously returned search tab view (#3326).
    @available(iOS 27.0, *)
    private func replaceSearchTab(in container: TabController, at index: Int, activates: Bool) -> Bool {
        guard tabPanels.indices.contains(index), builtTabs.indices.contains(index) else { return false }
        let panel = tabPanels[index]
        guard tabStacks[panel] != nil else { return false }
        let expectedGen = tabHandoff.generation
        let firstResponder = Self.findFirstResponder(in: container.view)
        let detached: (
            snapshot: BuiltTabSnapshot,
            otherTabs: [UITab],
            displayPosition: Int,
            wasSelected: Bool,
            selectedOther: UITab?,
            compact: [String]?,
            prominent: String?
        )? = autoreleasepool {
            guard let old = builtTabs[index] as? UISearchTab else { return nil }
            let currentOrder = container.tabs
            guard let position = currentOrder.firstIndex(where: { $0 === old }) else { return nil }
            let snapshot = BuiltTabSnapshot(old)
            let wasSelected = container.selectedTab === old
            let selectedOther = wasSelected ? nil : container.selectedTab
            let compact = container.compactTabIdentifiers
            let prominent = container.prominentTabIdentifier
            let others = currentOrder.filter { $0 !== old }
            UIView.performWithoutAnimation {
                withMutedTabProxy {
                    if others.isEmpty {
                        Self.clearTabsWithPlaceholder(container)
                    } else {
                        if wasSelected { container.selectedTab = others[0] }
                        container.setTabs(others, animated: false)
                    }
                }
            }
            // Drop Exact's reference to `old` inside this pool so UIKit releases
            // `old`'s `UIViewController.tab` association before creating the replacement.
            builtTabs[index] = NSNull()
            return (snapshot, others, position, wasSelected, selectedOther, compact, prominent)
        }
        guard let detached else { return false }
        guard tabHandoff.generation == expectedGen, tabController === container,
              var searchNav = tabStacks[panel] else { return false }
        var unpinnedNavs: [UINavigationController] = []
        if searchNav.tab != nil {
            guard let entry = unpinSingleStack(panel: panel, old: searchNav, expectedGen: expectedGen) else { return false }
            retireUnpinnedOriginal(entry)
            guard tabHandoff.generation == expectedGen, tabController === container else { return false }
            searchNav = entry.replacement
            unpinnedNavs = entry.replacementNavs
        }
        let replacement = UISearchTab { _ in searchNav }
        detached.snapshot.apply(to: replacement)
        replacement.automaticallyActivatesSearch = activates
        builtTabs[index] = replacement
        container.searchTabDeactivatedID = nil
        var rebuiltOrder = detached.otherTabs
        let insertAt = min(detached.displayPosition, rebuiltOrder.count)
        rebuiltOrder.insert(replacement, at: insertAt)
        UIView.performWithoutAnimation {
            withMutedTabProxy {
                container.setTabs(rebuiltOrder, animated: false)
                container.compactTabIdentifiers = detached.compact
                if detached.wasSelected {
                    container.selectedTab = replacement
                } else if let selectedOther = detached.selectedOther,
                          rebuiltOrder.contains(where: { $0 === selectedOther }) {
                    container.selectedTab = selectedOther
                }
                container.prominentTabIdentifier = detached.prominent
            }
        }
        if let firstResponder, !firstResponder.isFirstResponder,
           Self.responderWindow(firstResponder) != nil, firstResponder.canBecomeFirstResponder,
           Self.responderIsDescendant(firstResponder, of: container.view) {
            firstResponder.becomeFirstResponder()
        }
        if !replayingHatches {
            for newNav in unpinnedNavs {
                guard tabHandoff.generation == expectedGen, tabController === container else { break }
                prepareUnpinnedNav(newNav)
            }
        }
        return true
    }
    #endif

    /// Whether tab `index` has a place in the bar UIKit shows, rather than
    /// a row of More's list: UIKit fills a phone's bar with the first tabs
    /// and More; an iPad's floating bar and sidebar show them all.
    func builtTabInBar(_ index: Int) -> Bool {
        guard let bar = tabController?.tabBar, bar.window != nil, let count = bar.items?.count, count < builtTabs.count else { return true }
        return index < count - 1
    }

    struct TabContainerHandoff {
        let owned: UIViewController
        /// Kept alive across `mount(owned, ...)` until `replayTabsOnce()`'s autoreleasepool drains
        /// so the outgoing container deallocates after `owned.viewDidLoad()` completes.
        let retiring: UIViewController
        let parent: UIViewController
        let root: NodeView
        let heldInMore: Bool
        let offeredSelected: Int
        let offeredTabNodes: [UInt32]
        let unpinnedFreshNavs: [(panel: UInt32, nav: UINavigationController)]
        let reconciledBarIDs: Set<ObjectIdentifier>
        let term: Int
    }

    /// The module's `tabContainer`, when it is connected: the app's own
    /// container for these tabs' controllers, or nil.
    func askTabContainer(_ tabs: NavigationTabs, selected: Int) -> UIViewController? {
        // Re-entry: nested `installTabs` or `replayTabs` during `tabContainer` defers asking until this call returns.
        guard !tabHandoff.asking else { return nil }
        guard let natives = presenter.session?.natives, natives.hatchesConnected, natives.hasTabContainerHatch else { return nil }
        tabHandoff.asking = true
        defer { tabHandoff.asking = false }
        let names = tabs.panels.map { $0.props["id"] ?? "" }
        let offered = tabPanels.compactMap { tabStacks[$0] }
        let returned = natives.tabContainerHatch(names: names, nodes: tabs.tabs.map(\.id), selected: selected, controllers: offered) as? UIViewController
        if let returned {
            Self.protectOwnedStandaloneTabBars(in: returned, stacks: offered)
        }
        return returned
    }

    func isStillRetiring(_ retiring: UITabBarController?, root: NodeView) -> Bool {
        guard let retiring, presenter.session != nil else { return false }
        return tabController === retiring && self.container === root
    }

    func prepareTabContainerHandoff(natives: any NativeModuleHosting) -> TabContainerHandoff? {
        if tabController == nil, let drawn = tabOwner as? DrawnTabContainer {
            return prepareDrawnTabContainerHandoff(drawn, natives: natives)
        }
        guard !tabsHatched || (!tabContainerAsked && natives.hasTabContainerHatch && !tabHandoff.asking) else { return nil }
        weak let retiring = tabController
        let installGen = tabHandoff.generation
        let initialNavs = tabPanels.compactMap { tabStacks[$0] }
        var priorItems = retiring.map { Self.collectTabBarItems(initialNavs, in: $0) } ?? []
        tabHandoff.priorItems = priorItems
        if !tabsHatched, let container = retiring {
            tabsHatched = true
            // Drain ObjC autoreleases from `tabs` event 0 before `detachBuiltTabsForHandoff` so
            // accessing `selectedViewController` in the hatch does not falsely keep `UIViewController.tab` alive.
            autoreleasepool { natives.tabsHatch(container, event: 0) }
            guard retiring != nil, tabController === retiring, tabHandoff.generation == installGen else {
                tabHandoff.priorItems = []
                return nil
            }
        }
        guard !tabContainerAsked, natives.hasTabContainerHatch, !tabHandoff.asking,
              presenter.modalHost.routes.isEmpty, !presenter.modalHost.inTransition, presentedNavigations.isEmpty,
              let root = self.container, let tabs = NavigationTabs.of(root, presenter),
              let initialContainer = retiring, let parent = initialContainer.parent else {
            tabHandoff.priorItems = []
            return nil
        }
        let navs = tabPanels.compactMap { tabStacks[$0] }
        Self.mergeTabBarItems(Self.collectTabBarItems(navs, in: initialContainer), into: &priorItems)
        tabHandoff.priorItems = priorItems
        // Capture legacy/selection state and detach `UITab`s in one autoreleasepool so reading
        // `selectedViewController` does not leave Exact's `UITab` autoreleased across `unpinRetainedTabsForHandoff`.
        let snapshot: DeclinedTabSnapshot = autoreleasepool {
            let hasBuiltTabs = !builtTabs.isEmpty
            let legacyOrder = hasBuiltTabs ? nil : initialContainer.viewControllers
            #if os(iOS)
            let legacyCustomizable = hasBuiltTabs ? nil : initialContainer.customizableViewControllers
            let restoreCustomizable = !hasBuiltTabs
            let legacyMoreItem: UITabBarItem? = (!hasBuiltTabs && (legacyOrder?.count ?? 0) > 5)
                ? initialContainer.moreNavigationController.tabBarItem : nil
            #else
            let legacyCustomizable: [UIViewController]? = nil
            let restoreCustomizable = false
            let legacyMoreItem: UITabBarItem? = nil
            #endif
            let selected = initialContainer.selectedViewController
            let selectedWasMounted = selected?.viewIfLoaded?.isDescendant(of: initialContainer.view) == true
            let wasInMoreList = more != nil && selected === more
            let preAskRouterTab = routerTab
            let preAskTabItems = tabItems
            let firstResponder = Self.findFirstResponder(in: selected)
            let builtState = detachBuiltTabsForHandoff(initialContainer)
            return DeclinedTabSnapshot(
                viewControllers: legacyOrder,
                customizableViewControllers: legacyCustomizable,
                restoreCustomizable: restoreCustomizable,
                moreTabBarItem: legacyMoreItem,
                selected: selected,
                selectedWasMounted: selectedWasMounted,
                wasInMoreList: wasInMoreList,
                preAskRouterTab: preAskRouterTab,
                preAskTabItems: preAskTabItems,
                firstResponder: firstResponder,
                builtState: builtState
            )
        }
        if snapshot.builtState != nil {
            // Exact's `UITab`-backed container is already empty after `detachBuiltTabsForHandoff`.
            // Rebind pre-offer items onto a clean offscreen anchor bar before `askTabContainer`.
            Self.rebindRetiredTabBarItems(priorItems)
        }
        guard isStillRetiring(retiring, root: root), tabHandoff.generation == installGen else {
            tabHandoff.detachedBuiltSearch = nil
            tabHandoff.priorItems = []
            return nil
        }
        let pinnedReplacements = unpinRetainedTabsForHandoff(expectedGen: installGen)
        guard isStillRetiring(retiring, root: root), tabHandoff.generation == installGen else {
            for entry in pinnedReplacements {
                releaseUnpinnedReplacement(entry)
                retireUnpinnedOriginal(entry)
            }
            tabHandoff.detachedBuiltSearch = nil
            tabHandoff.priorItems = []
            return nil
        }
        tabHandoff.replacedPinnedStacks = pinnedReplacements
        if !pinnedReplacements.isEmpty {
            Self.mergeTabBarItems(pinnedReplacements.compactMap { $0.replacement.tabBarItem }, into: &priorItems)
            tabHandoff.priorItems = priorItems
        }
        tabContainerAsked = true
        // The stacks go without Exact's clearance for the rows above the tablist's room (LLP 1083.000 D4), and get none until
        // they have moved; when Exact's container keeps them, the next pass gives it back
        releaseRowStacks()
        guard isStillRetiring(retiring, root: root), tabHandoff.generation == installGen else {
            siblings.rowStacksHeld = false
            let replaced = tabHandoff.replacedPinnedStacks
            tabHandoff.replacedPinnedStacks = []
            retireUnpinnedOriginalStacks(replaced)
            tabHandoff.detachedBuiltSearch = nil
            tabHandoff.priorItems = []
            return nil
        }
        // On the legacy `viewControllers` path offer the stacks in place so an untouched decline never disturbs
        // UIKit's bar; on the `UITab` path Exact's `UITab`s were already released above so synchronous `setTabs(...)`
        // adoption never hits UIKit's shared-controller exception.
        let offeredSelected = routerTab
        let offeredTabNodes = tabs.tabs.map(\.id)
        let offeredNavs = tabPanels.compactMap { tabStacks[$0] }
        let preAskSceneResponder = Self.findFirstResponderInScene(of: retiring?.viewIfLoaded?.window)
        var owned: UIViewController?
        let explicitlyResignedResponder = Self.observeExplicitResign(
            of: snapshot.builtState == nil ? snapshot.firstResponder : nil,
            selected: snapshot.selected,
            in: retiring as? TabController
        ) {
            autoreleasepool {
                owned = askTabContainer(tabs, selected: offeredSelected)
            }
        }
        func mergeOfferedItems() -> [UITabBarItem] {
            var all = priorItems
            Self.mergeTabBarItems(offeredNavs.compactMap(\.tabBarItem), into: &all)
            Self.mergeTabBarItems(tabPanels.compactMap { tabStacks[$0]?.tabBarItem }, into: &all)
            return all
        }
        guard let owned else {
            siblings.rowStacksHeld = false
            if let container = retiring, isStillRetiring(container, root: root), tabHandoff.generation == installGen {
                let postAskResponder = Self.findFirstResponderInScene(of: container.viewIfLoaded?.window)
                let callbackResponder: UIResponder? = (postAskResponder != nil
                    && postAskResponder !== preAskSceneResponder
                    && !(postAskResponder is ExactView)) ? postAskResponder : nil
                let replaced = tabHandoff.replacedPinnedStacks
                tabHandoff.replacedPinnedStacks = []
                let (keptNavs, keptReplacements) = restoreUnpinnedTabsAfterDecline(replaced, in: container, expectedGen: installGen)
                if isStillRetiring(container, root: root), tabHandoff.generation == installGen {
                    restoreAfterDeclinedTabContainer(container, tabs: tabs, snapshot: snapshot,
                                                     expectedGen: installGen, callbackResponder: callbackResponder,
                                                     restoreSnapshotResponder: !explicitlyResignedResponder,
                                                     keptUnpinnedNavs: keptNavs, keptReplacements: keptReplacements)
                } else {
                    tabHandoff.detachedBuiltSearch = nil
                }
                if isStillRetiring(container, root: root), tabHandoff.generation == installGen {
                    var activeItems = Self.collectTabBarItems(tabPanels.compactMap { tabStacks[$0] }, in: container)
                    #if os(iOS)
                    if tabPanels.count > 5, let moreItem = container.moreNavigationController.tabBarItem {
                        activeItems.append(moreItem)
                    }
                    #endif
                    let activeIDs = Set(activeItems.map(ObjectIdentifier.init))
                    let displaced = priorItems.filter { !activeIDs.contains(ObjectIdentifier($0)) }
                    Self.rebindRetiredTabBarItems(displaced)
                } else {
                    Self.rebindRetiredTabBarItems(mergeOfferedItems())
                }
            } else {
                let replaced = tabHandoff.replacedPinnedStacks
                tabHandoff.replacedPinnedStacks = []
                retireUnpinnedOriginalStacks(replaced)
                tabHandoff.detachedBuiltSearch = nil
                Self.rebindRetiredTabBarItems(mergeOfferedItems())
            }
            tabHandoff.priorItems = []
            return nil
        }
        tabHandoff.pendingAppContainer = true
        Self.protectOwnedStandaloneTabBars(in: owned, stacks: tabPanels.compactMap { tabStacks[$0] })
        guard isStillRetiring(retiring, root: root), tabHandoff.generation == installGen else {
            abortTabContainerHandoff(natives, discarding: owned, items: mergeOfferedItems(), stacks: offeredNavs)
            return nil
        }
        if let container = retiring {
            let postAskNavs = tabPanels.compactMap { tabStacks[$0] }
            Self.mergeTabBarItems(Self.collectTabBarItems(postAskNavs, in: container), into: &priorItems)
            tabHandoff.priorItems = priorItems
        }
        projectSidebarFooter(nil)
        #if os(iOS)
        // The app's container holds no accessory of Exact's, and the hatch hears the end of Exact's after its last
        // write; no pass claims one there meanwhile, and the block may go back as soon as the row is back home
        tabAccessoryHandingOff = true
        releaseTabAccessory(animated: false, publish: false)
        #endif
        guard isStillRetiring(retiring, root: root), tabHandoff.generation == installGen else {
            abortTabContainerHandoff(natives, discarding: owned, items: mergeOfferedItems(), stacks: offeredNavs)
            return nil
        }
        if let container = retiring, tabsHatched {
            tabsHatched = false
            natives.tabsHatch(container, event: 1)
        }
        guard isStillRetiring(retiring, root: root), tabHandoff.generation == installGen else {
            abortTabContainerHandoff(natives, discarding: owned, items: mergeOfferedItems(), stacks: offeredNavs)
            return nil
        }
        // Release More with Exact's container. The routes UIKit moved into it go first to their tab's own controller,
        // which the app's container now shows; a plain tab More showed is the app's container's already
        let heldInMore = moreTab != nil
        if let more, let tab = moreTab, let own = tabStack(tab) as? UINavigationController {
            setRoutes(more.stackRoutes.compactMap { $0 as? RouteController }, in: own)
            guard isStillRetiring(retiring, root: root), tabHandoff.generation == installGen else {
                abortTabContainerHandoff(natives, discarding: owned, items: mergeOfferedItems(), stacks: offeredNavs)
                return nil
            }
        }
        if let more, primaryNavigation === more { primaryNavigation = tabStack(routerTab) as? UINavigationController }
        releaseMore()
        guard let container = retiring, isStillRetiring(container, root: root), tabHandoff.generation == installGen else {
            abortTabContainerHandoff(natives, discarding: owned, items: mergeOfferedItems(), stacks: offeredNavs)
            return nil
        }
        tablistRoot = nil
        tablistOwed = nil
        tablistHidBar = false
        tabBarWishRoute = nil
        tabTint = nil
        // Detach Exact's container from the window before clearing its controllers so UIKit
        // delivers balanced disappearance callbacks and any reentrant `didMoveToWindow` retirement runs
        // before ownership transfers to `owned`.
        detachFromParent(container)
        guard isStillRetiring(retiring, root: root), tabHandoff.generation == installGen else {
            abortTabContainerHandoff(natives, discarding: owned, items: mergeOfferedItems(), stacks: offeredNavs)
            return nil
        }
        let (term, unpinnedFreshNavs, reconciledBarIDs) = retireExactTabControllerForHandoff(
            container, replacingWith: owned, offeredSelected: offeredSelected, priorItems: priorItems)
        return TabContainerHandoff(owned: owned, retiring: container, parent: parent, root: root,
                                   heldInMore: heldInMore, offeredSelected: offeredSelected,
                                   offeredTabNodes: offeredTabNodes, unpinnedFreshNavs: unpinnedFreshNavs,
                                   reconciledBarIDs: reconciledBarIDs, term: term)
    }

    func abortTabContainerHandoff(_ natives: any NativeModuleHosting, discarding owned: UIViewController? = nil,
                                  items: [UITabBarItem] = [], stacks: [UIViewController] = []) {
        #if os(iOS)
        tabAccessoryHandingOff = false
        #endif
        siblings.rowStacksHeld = false
        tabHandoff.detachedBuiltSearch = nil
        var protected = items
        Self.mergeTabBarItems(tabHandoff.priorItems, into: &protected)
        tabHandoff.priorItems = []
        if let owned {
            Self.protectOwnedStandaloneTabBars(in: owned, stacks: stacks, extraItems: protected)
        }
        Self.rebindRetiredTabBarItems(protected)
        if !tabHandoff.replacedPinnedStacks.isEmpty {
            let replaced = tabHandoff.replacedPinnedStacks
            tabHandoff.replacedPinnedStacks = []
            retireUnpinnedOriginalStacks(replaced)
        }
        if tabHandoff.pendingAppContainer {
            tabHandoff.pendingAppContainer = false
            if !hasAppTabContainer { natives.tabsHatch(nil, event: 3) }
        }
    }

    func isHeldByExact(_ nav: UIViewController, in container: UIViewController) -> Bool {
        nav.parent === container || (more != nil && nav.parent === more)
    }

    func detachFromParent(_ nav: UIViewController) {
        // Re-entry while `nav` is already detaching (e.g., `didMoveToWindow` calling `retireTabs`
        // after re-adopting and re-retiring `nav`) flags a bounded follow-up pass on the outer call.
        if tabHandoff.detachingOwner === nav {
            tabHandoff.redetachOwner = true
            return
        }
        guard nav.parent != nil || nav.viewIfLoaded?.superview != nil else { return }
        let previous = tabHandoff.detachingOwner
        let previousRedetach = tabHandoff.redetachOwner
        tabHandoff.detachingOwner = nav
        tabHandoff.redetachOwner = false
        defer {
            tabHandoff.detachingOwner = previous
            tabHandoff.redetachOwner = previousRedetach
        }
        var passes = 0
        repeat {
            tabHandoff.redetachOwner = false
            passes += 1
            let originalParent = nav.parent
            let wasOwner = tabOwner === nav
            let term = tabOwnerTerm
            if originalParent != nil { nav.willMove(toParent: nil) }
            if tabOwner === nav && (!wasOwner || tabOwnerTerm != term) { return }
            if originalParent == nil || nav.parent === originalParent {
                nav.viewIfLoaded?.removeFromSuperview()
            }
            if tabOwner === nav && (!wasOwner || tabOwnerTerm != term) { return }
            if nav.parent === originalParent, nav.parent != nil { nav.removeFromParent() }
        } while tabHandoff.redetachOwner && passes < 4 && tabOwner !== nav
            && (nav.parent != nil || nav.viewIfLoaded?.superview != nil)
    }

    @discardableResult
    func detachStolenStacks(_ navs: [UIViewController], in container: UIViewController) -> Bool {
        let stolen = navs.filter { nav in
            if #available(iOS 18.0, tvOS 18.0, *),
               let foreignTBC = nav.tab?.tabBarController, foreignTBC !== container {
                return false
            }
            return (nav.parent != nil && !isHeldByExact(nav, in: container))
                || (nav.parent == nil && nav.viewIfLoaded?.superview != nil)
        }
        guard !stolen.isEmpty else { return false }
        presenter.session?.log("hatch: tabContainer took the tabs' stacks but returned no container; Exact's has them back")
        for nav in stolen { detachFromParent(nav) }
        return true
    }

    func withMutedTabProxy(_ body: () -> Void) {
        let proxy = tabProxy
        let previousMuted = proxy?.muted ?? false
        let previousSuppressed = tabHandoff.suppressingSelection
        proxy?.muted = true
        tabHandoff.suppressingSelection = true
        defer {
            proxy?.muted = previousMuted
            tabHandoff.suppressingSelection = previousSuppressed
        }
        body()
    }

    /// Detach stacks still owned by Exact's retiring tab bar controller before the app's container
    /// mounts, without disturbing stacks or items the app's container already adopted synchronously.
    func detachStacks(_ navs: [UIViewController], inside container: UIViewController) {
        for nav in navs where nav.parent.map({ sequence(first: $0, next: \.parent).contains { $0 === container } }) == true {
            detachFromParent(nav)
        }
    }

    func retireExactTabControllerForHandoff(_ container: UITabBarController, replacingWith owned: UIViewController,
                                            offeredSelected: Int,
                                            priorItems: [UITabBarItem]) -> (term: Int, unpinnedFreshNavs: [(panel: UInt32, nav: UINavigationController)], reconciledBarIDs: Set<ObjectIdentifier>) {
        let navs = tabPanels.compactMap { tabStacks[$0] }
        var items = priorItems
        Self.mergeTabBarItems(Self.collectTabBarItems(navs, in: container), into: &items)
        tabHandoff.priorItems = []
        let replaced = tabHandoff.replacedPinnedStacks
        tabHandoff.replacedPinnedStacks = []
        let unpinnedFreshNavs: [(panel: UInt32, nav: UINavigationController)] = replaced.flatMap { entry in
            entry.replacementNavs.map { (entry.panel, $0) }
        }
        let wasLegacy = builtTabs.isEmpty && tabHandoff.detachedBuiltSearch == nil
        #if os(iOS)
        sidebarControls = SidebarControlsState()
        #endif
        tabController = nil
        tabOwner = owned
        tabHandoff.pendingAppContainer = false
        tabHandoff.detachedBuiltSearch = nil
        let term = tabOwnerTerm
        tabHandoff.lastDeliveredTab = (term, offeredSelected)
        builtTabs = []
        clearExactTabController(container)
        detachStacks(navs, inside: container)
        if wasLegacy {
            Self.protectTabBarItems(items, of: container)
        }
        var reconciledBarIDs = rebindAdoptedTabBarControllers(in: owned, owning: navs, excluding: container, term: term)
        var reconciliationComplete = true
        if tabOwnerTerm == term, tabOwner === owned, presenter.session != nil {
            let reconciled = Self.reconcileAcceptedHandoffItems(items, in: owned, stacks: navs, excludingBarIDs: reconciledBarIDs)
            reconciledBarIDs = reconciled.barIDs
            reconciliationComplete = reconciled.complete
        } else {
            Self.rebindRetiredTabBarItems(items)
        }
        if reconciliationComplete {
            Self.disarmRetiredTabBarGuard(on: container.tabBar)
        }
        retireUnpinnedOriginalStacks(replaced)
        return (term, unpinnedFreshNavs, reconciledBarIDs)
    }

    func notifyAppTabSelection(_ index: Int) {
        guard hasAppTabContainer, tabPanels.indices.contains(index) else { return }
        if tabHandoff.lastDeliveredTab?.term == tabOwnerTerm && tabHandoff.lastDeliveredTab?.index == index { return }
        tabHandoff.lastDeliveredTab = (tabOwnerTerm, index)
        presenter.session?.natives.tabsHatch(nil, event: 2, index: index)
    }
}

extension TabDelegateProxy {
    /// A tap on a `UITab`, before UIKit selects it: the app's delegate, then
    /// the router (`mayShow`), as `shouldSelect` asks for a controller.
    @available(iOS 18.0, tvOS 18.0, *)
    @objc func tabBarController(_ tabs: UITabBarController, shouldSelectTab tab: UITab) -> Bool {
        guard !muted else { return true }
        if app?.tabBarController?(tabs, shouldSelectTab: tab) == false { return false }
        guard let host, !host.builtTabs.isEmpty, tabs === host.tabController, let controller = host.controller(ofTab: tab) else { return true }
        return host.mayShow(tabs, controller)
    }

    @available(iOS 18.0, tvOS 18.0, *)
    @objc func tabBarController(_ tabs: UITabBarController, didSelectTab tab: UITab, previousTab: UITab?) {
        guard !muted else { return }
        let app = self.app
        if let host, !host.builtTabs.isEmpty, tabs === host.tabController { host.followUIKit(tabs) }
        app?.tabBarController?(tabs, didSelectTab: tab, previousTab: previousTab)
    }

    #if os(iOS)
    /// The sidebar's Edit hid or moved tabs, as More's Edit moves them (`syncNextTurn`).
    @available(iOS 18.0, tvOS 18.0, *)
    @objc func tabBarController(_ tabs: UITabBarController, displayOrderDidChangeFor group: UITabGroup) {
        guard !muted else { return }
        let app = self.app
        host?.syncNextTurn()
        app?.tabBarController?(tabs, displayOrderDidChangeFor: group)
    }

    @available(iOS 18.0, tvOS 18.0, *)
    @objc func tabBarController(_ tabs: UITabBarController, visibilityDidChangeFor changed: [UITab]) {
        guard !muted else { return }
        let app = self.app
        host?.syncNextTurn()
        app?.tabBarController?(tabs, visibilityDidChangeFor: changed)
    }
    #endif
}
#endif
