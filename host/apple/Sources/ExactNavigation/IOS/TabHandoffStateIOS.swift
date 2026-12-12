// Transient handoff state, snapshot, and identifier helpers for `tabContainer` handoff and recovery.
#if os(iOS) || os(tvOS)
import UIKit
import ExactKit

/// Record of a stack controller temporarily replaced because a retained `UITab` kept
/// `UIViewController.tab != nil` across a `tabContainer` offer.
struct ReplacedPinnedStack {
    let panel: UInt32
    let original: UIViewController
    let replacement: UIViewController
    let originalSplit: SplitIOS?
    let replacementSplit: SplitIOS?

    var replacementNavs: [UINavigationController] {
        if let nav = replacement as? UINavigationController { return [nav] }
        if let split = replacementSplit { return [split.list, split.detail] + [split.inspector].compactMap { $0 } }
        return []
    }
}

/// Transient state for cold-launch `tabContainer` handoff, re-entrancy serialization,
/// and retired `UITabBarItem` protection (`NavigationTabsIOS.swift`, `TabsIOS.swift`).
struct TabHandoffState {
    var replaying = false
    var replayPending = false
    var asking = false
    var generation: UInt64 = 0
    var pendingAppContainer = false
    var suppressingSelection = false
    weak var detachingOwner: UIViewController?
    var redetachOwner = false
    /// Latest `(tabOwnerTerm, index)` already delivered to an app-owned container via `tabContainer`
    /// initial selection or `tabs` event 2 so `replayTabsOnce` never duplicates a selection already sent.
    var lastDeliveredTab: (term: Int, index: Int)?
    /// Non-nil while Exact's `UITab`s are transiently released during cold-launch handoff;
    /// holds the prior `builtSearch` index so re-entrant `sync()`/`checkTabs()`/`syncItems()`
    /// continue treating the container as `UITab`-backed.
    var detachedBuiltSearch: Int??
    /// Pre-handoff `UITabBarItem`s (including displaced originals) protected if handoff aborts via `retireTabs()`.
    var priorItems: [UITabBarItem] = []
    /// Stack controllers temporarily swapped out because a retained `UITab` kept `UIViewController.tab != nil`.
    var replacedPinnedStacks: [ReplacedPinnedStack] = []
    /// Suppresses premature `routeHatch` dispatch while migrating routes across temporary unpinned
    /// split/stack controllers before `tabContainer` resolves; suppressed hatches run in `replayHatches`
    /// or `prepareUnpinnedNav` once the surviving stack owns them.
    var deferRouteHatches = false
}

extension NavigationHost {
    /// Return a stable, unique native `UITab.identifier` across a controller (`UITab.h` requires
    /// uniqueness): preserves unique authored identifiers (never consuming an ID reserved by another
    /// tab) and disambiguates collisions with `panelID`.
    static func uniqueTabIdentifier(_ raw: String, panelID: UInt32, used: inout Set<String>,
                                    reserved: Set<String> = []) -> String {
        if used.insert(raw).inserted { return raw }
        var candidate = "\(raw)#\(panelID)"
        var suffix = 2
        while used.contains(candidate) || reserved.contains(candidate) {
            candidate = "\(raw)#\(panelID)-\(suffix)"
            suffix += 1
        }
        used.insert(candidate)
        return candidate
    }

    @available(iOS 18.0, tvOS 18.0, *)
    struct BuiltTabSnapshot {
        weak var existing: UITab?
        let identifier: String
        let title: String
        let subtitle: String?
        let image: UIImage?
        let selectedImage: UIImage?
        let badgeValue: String?
        let isEnabled: Bool?
        let accessibilityIdentifier: String?
        let accessibilityLabel: String?
        let accessibilityAttributedLabel: NSAttributedString?
        let accessibilityHint: String?
        let accessibilityAttributedHint: NSAttributedString?
        let accessibilityValue: String?
        let accessibilityAttributedValue: NSAttributedString?
        let accessibilityLanguage: String?
        let accessibilityTraits: UIAccessibilityTraits
        let isAccessibilityElement: Bool
        let accessibilityElementsHidden: Bool
        let accessibilityViewIsModal: Bool
        let shouldGroupAccessibilityChildren: Bool
        let accessibilityRespondsToUserInteraction: Bool
        let accessibilityNavigationStyle: UIAccessibilityNavigationStyle
        let accessibilityContainerType: UIAccessibilityContainerType
        let accessibilityUserInputLabels: [String]?
        let accessibilityAttributedUserInputLabels: [NSAttributedString]?
        let accessibilityCustomActions: [UIAccessibilityCustomAction]?
        let accessibilityCustomRotors: [UIAccessibilityCustomRotor]?
        let isHidden: Bool
        let isHiddenByDefault: Bool
        let allowsHiding: Bool
        let preferredPlacement: UITab.Placement
        let userInfo: Any?
        #if os(iOS)
        let accessibilityDirectTouchOptions: UIAccessibility.DirectTouchOptions
        let accessibilityDragSourceDescriptors: [UIAccessibilityLocationDescriptor]?
        let accessibilityDropPointDescriptors: [UIAccessibilityLocationDescriptor]?
        let isSpringLoaded: Bool
        let automaticallyActivatesSearch: Bool?
        #endif

        init(_ tab: UITab) {
            existing = tab
            identifier = tab.identifier
            title = tab.title
            subtitle = tab.subtitle
            image = tab.image
            if #available(iOS 26.1, tvOS 26.1, *) { selectedImage = tab.selectedImage } else { selectedImage = nil }
            badgeValue = tab.badgeValue
            if #available(iOS 18.4, tvOS 18.4, *) { isEnabled = tab.isEnabled } else { isEnabled = nil }
            accessibilityIdentifier = tab.accessibilityIdentifier
            accessibilityLabel = tab.accessibilityLabel
            accessibilityAttributedLabel = tab.accessibilityAttributedLabel
            accessibilityHint = tab.accessibilityHint
            accessibilityAttributedHint = tab.accessibilityAttributedHint
            accessibilityValue = tab.accessibilityValue
            accessibilityAttributedValue = tab.accessibilityAttributedValue
            accessibilityLanguage = tab.accessibilityLanguage
            accessibilityTraits = tab.accessibilityTraits
            isAccessibilityElement = tab.isAccessibilityElement
            accessibilityElementsHidden = tab.accessibilityElementsHidden
            accessibilityViewIsModal = tab.accessibilityViewIsModal
            shouldGroupAccessibilityChildren = tab.shouldGroupAccessibilityChildren
            accessibilityRespondsToUserInteraction = tab.accessibilityRespondsToUserInteraction
            accessibilityNavigationStyle = tab.accessibilityNavigationStyle
            accessibilityContainerType = tab.accessibilityContainerType
            accessibilityUserInputLabels = tab.accessibilityUserInputLabels
            accessibilityAttributedUserInputLabels = tab.accessibilityAttributedUserInputLabels
            accessibilityCustomActions = tab.accessibilityCustomActions
            accessibilityCustomRotors = tab.accessibilityCustomRotors
            isHidden = tab.isHidden
            isHiddenByDefault = tab.isHiddenByDefault
            allowsHiding = tab.allowsHiding
            preferredPlacement = tab.preferredPlacement
            userInfo = tab.userInfo
            #if os(iOS)
            accessibilityDirectTouchOptions = tab.accessibilityDirectTouchOptions
            accessibilityDragSourceDescriptors = tab.accessibilityDragSourceDescriptors
            accessibilityDropPointDescriptors = tab.accessibilityDropPointDescriptors
            isSpringLoaded = tab.isSpringLoaded
            if #available(iOS 26.0, *), let search = tab as? UISearchTab {
                automaticallyActivatesSearch = search.automaticallyActivatesSearch
            } else {
                automaticallyActivatesSearch = nil
            }
            #endif
        }

        func apply(to tab: UITab) {
            tab.title = title
            tab.subtitle = subtitle
            tab.image = image
            if #available(iOS 26.1, tvOS 26.1, *) { tab.selectedImage = selectedImage }
            tab.badgeValue = badgeValue
            if #available(iOS 18.4, tvOS 18.4, *), let isEnabled { tab.isEnabled = isEnabled }
            tab.accessibilityIdentifier = accessibilityIdentifier
            if let attributed = accessibilityAttributedLabel { tab.accessibilityAttributedLabel = attributed }
            else { tab.accessibilityLabel = accessibilityLabel }
            if let attributed = accessibilityAttributedHint { tab.accessibilityAttributedHint = attributed }
            else { tab.accessibilityHint = accessibilityHint }
            if let attributed = accessibilityAttributedValue { tab.accessibilityAttributedValue = attributed }
            else { tab.accessibilityValue = accessibilityValue }
            tab.accessibilityLanguage = accessibilityLanguage
            tab.accessibilityTraits = accessibilityTraits
            tab.isAccessibilityElement = isAccessibilityElement
            tab.accessibilityElementsHidden = accessibilityElementsHidden
            tab.accessibilityViewIsModal = accessibilityViewIsModal
            tab.shouldGroupAccessibilityChildren = shouldGroupAccessibilityChildren
            tab.accessibilityRespondsToUserInteraction = accessibilityRespondsToUserInteraction
            tab.accessibilityNavigationStyle = accessibilityNavigationStyle
            tab.accessibilityContainerType = accessibilityContainerType
            if let attributed = accessibilityAttributedUserInputLabels { tab.accessibilityAttributedUserInputLabels = attributed }
            else { tab.accessibilityUserInputLabels = accessibilityUserInputLabels }
            tab.accessibilityCustomActions = accessibilityCustomActions
            tab.accessibilityCustomRotors = accessibilityCustomRotors
            tab.isHidden = isHidden
            tab.isHiddenByDefault = isHiddenByDefault
            tab.allowsHiding = allowsHiding
            tab.preferredPlacement = preferredPlacement
            tab.userInfo = userInfo
            #if os(iOS)
            tab.accessibilityDirectTouchOptions = accessibilityDirectTouchOptions
            tab.accessibilityDragSourceDescriptors = accessibilityDragSourceDescriptors
            tab.accessibilityDropPointDescriptors = accessibilityDropPointDescriptors
            tab.isSpringLoaded = isSpringLoaded
            if #available(iOS 26.0, *), let search = tab as? UISearchTab, let activates = automaticallyActivatesSearch {
                search.automaticallyActivatesSearch = activates
            }
            #endif
        }
    }

    static func responderWindow(_ responder: UIResponder) -> UIWindow? {
        if let view = responder as? UIView { return view.window }
        if let vc = responder as? UIViewController {
            if let window = vc.viewIfLoaded?.window { return window }
            var current: UIResponder? = vc.next
            while let next = current {
                if let window = next as? UIWindow { return window }
                if let view = next as? UIView, let window = view.window { return window }
                current = next.next
            }
        }
        return nil
    }

    static func responderIsDescendant(_ responder: UIResponder, of root: UIView) -> Bool {
        if let view = responder as? UIView { return view.isDescendant(of: root) }
        if let vc = responder as? UIViewController { return vc.viewIfLoaded?.isDescendant(of: root) == true }
        return false
    }

    static func findFirstResponder(in root: UIView?) -> UIView? {
        guard let root else { return nil }
        var views = [root]
        while let view = views.popLast() {
            if view.isFirstResponder { return view }
            views += view.subviews
        }
        return nil
    }

    static func findFirstResponder(in rootController: UIViewController?) -> UIResponder? {
        guard let rootController else { return nil }
        var controllers = [rootController]
        var seen = Set<ObjectIdentifier>()
        while let vc = controllers.popLast() {
            guard seen.insert(ObjectIdentifier(vc)).inserted else { continue }
            if vc.isFirstResponder { return vc }
            if let viewResponder = findFirstResponder(in: vc.viewIfLoaded) { return viewResponder }
            if let presented = vc.presentedViewController { controllers.append(presented) }
            controllers += vc.children
            if let tbc = vc as? UITabBarController, let vcs = tbc.viewControllers { controllers += vcs }
            if let nav = vc as? UINavigationController { controllers += nav.viewControllers }
            if let split = vc as? UISplitViewController { controllers += split.viewControllers }
        }
        return nil
    }

    static func findFirstResponderInScene(of window: UIWindow?) -> UIResponder? {
        guard let window else { return nil }
        var windows = [window]
        for other in window.windowScene?.windows ?? [] where other !== window && other.isKeyWindow {
            windows.append(other)
        }
        for w in windows {
            if let viewResponder = findFirstResponder(in: w) { return viewResponder }
            if let vcResponder = findFirstResponder(in: w.rootViewController) { return vcResponder }
        }
        return nil
    }

    static func transferTabBarItem(from source: UIViewController, to target: UIViewController) {
        let item = source.tabBarItem
        source.tabBarItem = UITabBarItem()
        target.tabBarItem = item
    }

    func emptySplitColumns(_ columns: SplitIOS) {
        #if os(iOS)
        FrameClock.shared.drop(columns.searchState)
        columns.searchState.showInstalledDetail()
        columns.searchOwner?.detachSearch()
        #endif
        columns.empty.releasePlaceholder()
        emptyNavigationController(columns.detail)
        if let supplementary = columns.supplementary { emptyNavigationController(supplementary) }
        emptyNavigationController(columns.list)
        if let inspector = columns.inspector { emptyNavigationController(inspector) }
    }

    func retireSplitStacks(_ columns: SplitIOS) {
        #if os(iOS)
        FrameClock.shared.drop(columns.searchState)
        columns.searchState.showInstalledDetail()
        columns.searchOwner?.detachSearch()
        #endif
        columns.empty.releasePlaceholder()
        for nav in columns.allNavigations {
            retireStack(nav)
        }
    }

    func releaseSplitColumns(_ columns: SplitIOS) {
        #if os(iOS)
        FrameClock.shared.drop(columns.searchState)
        columns.searchState.showInstalledDetail()
        columns.searchOwner?.detachSearch()
        #endif
        columns.empty.releasePlaceholder()
        for nav in columns.allNavigations {
            release(nav)
        }
    }

    func retireUnpinnedOriginal(_ entry: ReplacedPinnedStack) {
        if let origNav = entry.original as? UINavigationController {
            retireStack(origNav)
        } else if let origSplit = entry.originalSplit {
            retireSplitStacks(origSplit)
        }
    }

    func releaseUnpinnedReplacement(_ entry: ReplacedPinnedStack) {
        if let freshNav = entry.replacement as? UINavigationController {
            release(freshNav)
        } else if let freshSplit = entry.replacementSplit {
            releaseSplitColumns(freshSplit)
        } else if let plain = entry.replacement as? PlainTab {
            plain.show(nil)
        } else if let pending = entry.replacement as? PendingTab, let child = pending.children.first {
            detachFromParent(child)
        }
    }

    private func installMigratedRoutes(_ routes: [RouteController], inspector: RouteController? = nil,
                                       into columns: SplitIOS, copiedFrom source: SplitIOS, expectedGen: UInt64) {
        // Suppress premature `routeHatch` calls while moving routes into temporary unpinned columns;
        // `replayHatches` or `prepareUnpinnedNav` delivers `routeHatch` once the final owner is known.
        let prevDefer = tabHandoff.deferRouteHatches
        tabHandoff.deferRouteHatches = true
        defer { tabHandoff.deferRouteHatches = prevDefer }
        columns.launchTop = source.launchTop
        columns.sidebarRow = source.sidebarRow
        columns.pressedRows = source.pressedRows
        columns.topLocation = source.topLocation
        columns.syncedRevision = source.syncedRevision
        columns.revealOwed = source.revealOwed
        #if os(iOS)
        if source.controller.traitOverrides.contains(UITraitHorizontalSizeClass.self) {
            columns.controller.traitOverrides.horizontalSizeClass = source.controller.traitOverrides.horizontalSizeClass
        }
        if let root = routes.first { columns.setSearchOwner(root, children: searchChildIDs(of: root.node)) }
        #endif
        let hidden = !barShows(columns.detail)
        columns.detail.setNavigationBarHidden(hidden, animated: false)
        stacks[ObjectIdentifier(columns.detail)]?.hidBar = hidden
        columns.applyControls(from: routes.first?.node)
        columns.show(routes, animated: false)
        if let inspector, columns.inspects, !columns.controller.isCollapsed, columns.settlesExpanded {
            let created = columns.inspector == nil
            let inspectorNav = columns.inspector ?? makeNavigation(first: inspector.node)
            if created, tabHandoff.generation != expectedGen {
                release(inspectorNav)
                return
            }
            columns.inspect(inspector, in: inspectorNav, animated: false)
            if created, columns.inspector !== inspectorNav {
                release(inspectorNav)
            } else if columns.inspector === inspectorNav {
                watchPops(inspectorNav)
            }
        }
        syncSplitPlaceholder(columns)
        if !replayingHatches { syncSplitBack(columns) }
        for nav in [columns.list, columns.detail] { watchPops(nav) }
    }

    func prepareUnpinnedNav(_ nav: UINavigationController) {
        if let columns = tabSplits.values.first(where: { $0.list === nav }) {
            prepareRoutes(nav.stackRoutes.compactMap { $0 as? RouteController }, in: nav,
                          splitDetail: .incoming(columns.detailRoutes.first))
        } else {
            prepareRoutes(nav.stackRoutes.compactMap { $0 as? RouteController }, in: nav)
        }
    }

    private static func isPinnedInForeignController(_ vc: UIViewController, excluding container: UITabBarController,
                                                    replacement: UIViewController) -> Bool {
        if #available(iOS 18.0, tvOS 18.0, *), let foreignTBC = vc.tab?.tabBarController, foreignTBC !== container {
            return true
        }
        if let parent = vc.parent, parent !== container, parent !== replacement {
            return true
        }
        return false
    }

    /// Replace a stack whose `UIViewController.tab` is still pinned by an externally retained `UITab`
    /// with a fresh controller of the same kind holding its routes, so UIKit never sees two `UITab`s
    /// share one controller and any foreign controller retaining `old` keeps its child untouched.
    @available(iOS 18.0, tvOS 18.0, *)
    func unpinSingleStack(panel: UInt32, old: UIViewController, expectedGen: UInt64) -> ReplacedPinnedStack? {
        let fresh: UIViewController
        var origSplit: SplitIOS?
        var freshSplit: SplitIOS?
        if let oldNav = old as? UINavigationController {
            let routes = oldNav.stackRoutes.compactMap { $0 as? RouteController }
            let newNav = makeNavigation(first: routes.first?.node, lazy: routes.isEmpty)
            guard tabHandoff.generation == expectedGen, tabStacks[panel] === old else {
                release(newNav)
                return nil
            }
            emptyNavigationController(oldNav)
            guard tabHandoff.generation == expectedGen, tabStacks[panel] === old else {
                release(newNav)
                return nil
            }
            newNav.title = oldNav.title
            Self.transferTabBarItem(from: oldNav, to: newNav)
            if !routes.isEmpty {
                newNav.setViewControllers(routes, animated: false)
                watchPops(newNav)
            }
            fresh = newNav
        } else if let oldPlain = old as? PlainTab {
            let route = oldPlain.route
            oldPlain.show(nil)
            guard tabHandoff.generation == expectedGen, tabStacks[panel] === old else { return nil }
            let newPlain = PlainTab()
            newPlain.host = self
            newPlain.title = oldPlain.title
            Self.transferTabBarItem(from: oldPlain, to: newPlain)
            newPlain.show(route)
            fresh = newPlain
        } else if let oldPending = old as? PendingTab {
            let child = oldPending.children.first
            if let child {
                detachFromParent(child)
                guard tabHandoff.generation == expectedGen, tabStacks[panel] === old else { return nil }
            }
            let newPending = PendingTab(navigation: oldPending.navigation)
            newPending.title = oldPending.title
            Self.transferTabBarItem(from: oldPending, to: newPending)
            if let child { newPending.install(child) }
            fresh = newPending
        } else if let oldColumns = tabSplits[panel], oldColumns.controller === old {
            let routes = oldColumns.held
            let inspectorRoute = oldColumns.inspecting
            let rule = oldColumns.rule ?? StackSplit(
                asked: true, list: oldColumns.listNode,
                width: Self.tabSplitWidth(routes.first?.node.props["navigationSplit"]), rows: [:]
            )
            let nextColumns = makeSplit(first: routes, rule: rule)
            guard tabHandoff.generation == expectedGen, tabStacks[panel] === old, tabSplits[panel] === oldColumns else {
                releaseSplitColumns(nextColumns)
                return nil
            }
            emptySplitColumns(oldColumns)
            guard tabHandoff.generation == expectedGen, tabStacks[panel] === old, tabSplits[panel] === oldColumns else {
                releaseSplitColumns(nextColumns)
                return nil
            }
            nextColumns.controller.title = oldColumns.controller.title
            Self.transferTabBarItem(from: oldColumns.controller, to: nextColumns.controller)
            installMigratedRoutes(routes, inspector: inspectorRoute, into: nextColumns, copiedFrom: oldColumns, expectedGen: expectedGen)
            guard tabHandoff.generation == expectedGen, tabStacks[panel] === old, tabSplits[panel] === oldColumns else {
                releaseSplitColumns(nextColumns)
                return nil
            }
            origSplit = oldColumns
            freshSplit = nextColumns
            fresh = nextColumns.controller
        } else {
            return nil
        }
        let entry = ReplacedPinnedStack(panel: panel, original: old, replacement: fresh,
                                        originalSplit: origSplit, replacementSplit: freshSplit)
        guard tabHandoff.generation == expectedGen, tabStacks[panel] === old,
              origSplit == nil || tabSplits[panel] === origSplit else {
            releaseUnpinnedReplacement(entry)
            return nil
        }
        if let oldNav = old as? UINavigationController, let newNav = fresh as? UINavigationController, primaryNavigation === oldNav {
            primaryNavigation = newNav
        }
        if let oldColumns = origSplit, let nextColumns = freshSplit {
            tabSplits[panel] = nextColumns
            if split === oldColumns { split = nextColumns }
            if primaryNavigation === oldColumns.list { primaryNavigation = nextColumns.list }
            else if primaryNavigation === oldColumns.detail { primaryNavigation = nextColumns.detail }
            else if let oldInspector = oldColumns.inspector, primaryNavigation === oldInspector { primaryNavigation = nextColumns.inspector }
        }
        tabStacks[panel] = fresh
        return entry
    }

    /// Swap only stacks whose `UIViewController.tab` remained non-nil after `detachBuiltTabsForHandoff`
    /// (for example, when app code retained Exact's `UITab` during `tabs` event 0).
    func unpinRetainedTabsForHandoff(expectedGen: UInt64) -> [ReplacedPinnedStack] {
        guard #available(iOS 18.0, tvOS 18.0, *) else { return [] }
        var replaced: [ReplacedPinnedStack] = []
        for panel in tabPanels {
            guard tabHandoff.generation == expectedGen else { break }
            guard let old = tabStacks[panel], old.tab != nil,
                  let entry = unpinSingleStack(panel: panel, old: old, expectedGen: expectedGen) else { continue }
            replaced.append(entry)
        }
        if tabHandoff.generation != expectedGen {
            for entry in replaced {
                releaseUnpinnedReplacement(entry)
                retireUnpinnedOriginal(entry)
            }
            return []
        }
        return replaced
    }

    /// Move routes back from temporary unpinned replacements after `tabContainer` returned `nil`,
    /// restoring reusable original stacks so Exact can reuse externally retained `UITab`s while
    /// keeping replacements intact for any original already mounted in a foreign controller.
    @discardableResult
    func restoreUnpinnedTabsAfterDecline(_ replaced: [ReplacedPinnedStack],
                                         in container: UITabBarController,
                                         expectedGen: UInt64) -> (keptNavs: [UINavigationController], replacements: [ObjectIdentifier: UIViewController]) {
        guard !replaced.isEmpty else { return ([], [:]) }
        detachForeignTabAssociations(replaced.map(\.replacement), excluding: container)
        Self.rebindRetiredTabBarItems(replaced.compactMap { $0.replacement.tabBarItem })
        func stillRestoring() -> Bool {
            tabHandoff.generation == expectedGen && tabController === container && presenter.session != nil
        }
        var keptNavs: [UINavigationController] = []
        var keptMap: [ObjectIdentifier: UIViewController] = [:]
        for entry in replaced {
            let panel = entry.panel
            let original = entry.original
            let replacement = entry.replacement
            guard stillRestoring() else {
                releaseUnpinnedReplacement(entry)
                retireUnpinnedOriginal(entry)
                continue
            }
            let replacementPinnedForeign: Bool
            if #available(iOS 18.0, tvOS 18.0, *),
               let foreignTBC = replacement.tab?.tabBarController, foreignTBC !== container {
                replacementPinnedForeign = true
            } else {
                replacementPinnedForeign = false
            }
            if !replacementPinnedForeign {
                detachFromParent(replacement)
                guard stillRestoring() else {
                    releaseUnpinnedReplacement(entry)
                    retireUnpinnedOriginal(entry)
                    continue
                }
            }
            if Self.isPinnedInForeignController(original, excluding: container, replacement: replacement) {
                if replacementPinnedForeign, #available(iOS 18.0, tvOS 18.0, *) {
                    if let freshEntry = unpinSingleStack(panel: panel, old: replacement, expectedGen: expectedGen) {
                        retireUnpinnedOriginal(entry)
                        retireUnpinnedOriginal(freshEntry)
                        guard stillRestoring() else { continue }
                        keptMap[ObjectIdentifier(original)] = freshEntry.replacement
                        keptNavs.append(contentsOf: freshEntry.replacementNavs)
                        continue
                    }
                    guard stillRestoring() else { continue }
                }
                retireUnpinnedOriginal(entry)
                guard stillRestoring() else { continue }
                keptMap[ObjectIdentifier(original)] = replacement
                keptNavs.append(contentsOf: entry.replacementNavs)
                continue
            }
            original.title = replacement.title
            Self.transferTabBarItem(from: replacement, to: original)
            if let origNav = original as? UINavigationController, let freshNav = replacement as? UINavigationController {
                let routes = freshNav.stackRoutes.compactMap { $0 as? RouteController }
                emptyNavigationController(freshNav)
                guard stillRestoring() else {
                    release(freshNav)
                    retireStack(origNav)
                    continue
                }
                if !routes.isEmpty {
                    origNav.setViewControllers(routes, animated: false)
                    guard stillRestoring() else {
                        release(freshNav)
                        release(origNav)
                        continue
                    }
                    watchPops(origNav)
                }
                if primaryNavigation === freshNav { primaryNavigation = origNav }
                tabStacks[panel] = original
                retireStack(freshNav)
            } else if let origPlain = original as? PlainTab, let freshPlain = replacement as? PlainTab {
                let route = freshPlain.route
                freshPlain.show(nil)
                guard stillRestoring() else { continue }
                origPlain.show(route)
                guard stillRestoring() else {
                    origPlain.show(nil)
                    continue
                }
                tabStacks[panel] = original
            } else if let origPending = original as? PendingTab, let freshPending = replacement as? PendingTab {
                let child = freshPending.children.first
                if let child {
                    detachFromParent(child)
                    guard stillRestoring() else { continue }
                }
                if let child {
                    origPending.install(child)
                    guard stillRestoring() else {
                        if child.parent === origPending { detachFromParent(child) }
                        continue
                    }
                }
                tabStacks[panel] = original
            } else if let origSplit = entry.originalSplit, let freshSplit = entry.replacementSplit {
                let routes = freshSplit.held
                let inspectorRoute = freshSplit.inspecting
                emptySplitColumns(freshSplit)
                guard stillRestoring() else {
                    releaseSplitColumns(freshSplit)
                    retireSplitStacks(origSplit)
                    continue
                }
                installMigratedRoutes(routes, inspector: inspectorRoute, into: origSplit, copiedFrom: freshSplit, expectedGen: expectedGen)
                guard stillRestoring() else {
                    releaseSplitColumns(freshSplit)
                    releaseSplitColumns(origSplit)
                    continue
                }
                tabSplits[panel] = origSplit
                tabStacks[panel] = original
                if split === freshSplit { split = origSplit }
                if primaryNavigation === freshSplit.list { primaryNavigation = origSplit.list }
                else if primaryNavigation === freshSplit.detail { primaryNavigation = origSplit.detail }
                else if let freshInspector = freshSplit.inspector, primaryNavigation === freshInspector { primaryNavigation = origSplit.inspector }
                retireSplitStacks(freshSplit)
            } else {
                tabStacks[panel] = original
            }
        }
        return (keptNavs, keptMap)
    }

    /// Retire original pinned stacks after `tabContainer` accepted their unpinned replacements.
    func retireUnpinnedOriginalStacks(_ replaced: [ReplacedPinnedStack]) {
        for entry in replaced {
            retireUnpinnedOriginal(entry)
        }
    }

    /// At a cold launch the module connects after first pixel: Exact's tab
    /// controller hears `tabs`, then `tabContainer` may take its stacks into
    /// the app's own container; the content moves once (LLP 1075.003 Q3 (c)).
    /// A sheet presented over the tabs keeps the controller it was presented
    /// from: the app's container takes their place once nothing is presented
    /// (each batch asks again until then).
    func replayTabs() {
        guard let natives = presenter.session?.natives, natives.hatchesConnected,
              tabController != nil || tabOwner is DrawnTabContainer else { return }
        if tabHandoff.asking {
            // Re-entry while `askTabContainer` runs defers until the active handoff finishes.
            if tabHandoff.replaying { tabHandoff.replayPending = true } else { syncNextTurn() }
            return
        }
        guard !tabHandoff.replaying else {
            tabHandoff.replayPending = true
            return
        }
        tabHandoff.replaying = true
        defer { tabHandoff.replaying = false }
        let passLimit = 8
        var passes = 0
        repeat {
            tabHandoff.replayPending = false
            passes += 1
            replayTabsOnce()
        } while tabHandoff.replayPending && passes < passLimit
        if tabHandoff.replayPending {
            tabHandoff.replayPending = false
            syncNextTurn()
        }
    }

    private func replayTabsOnce() {
        guard let natives = presenter.session?.natives, natives.hatchesConnected,
              tabController != nil || tabOwner is DrawnTabContainer else { return }
        // Drain retiring containers inside one pool while their `UITabBar`s carry non-retaining
        // deallocation guards (`protectTabBarItems`).
        autoreleasepool {
            guard let handoff = prepareTabContainerHandoff(natives: natives) else { return }
            func stillOwned() -> Bool {
                tabOwner === handoff.owned && tabOwnerTerm == handoff.term
                    && self.container === handoff.root && presenter.session != nil
            }
            guard stillOwned() else {
                #if os(iOS)
                tabAccessoryHandingOff = false
                #endif
                siblings.rowStacksHeld = false
                return
            }
            siblings.rowStacksHeld = false
            let mountStacks = tabPanels.compactMap { tabStacks[$0] }
            mount(handoff.owned, in: handoff.parent, at: handoff.root, term: handoff.term,
                  isAppContainer: true, offeredStacks: mountStacks, reconciledBarIDs: handoff.reconciledBarIDs)
            #if os(iOS)
            tabAccessoryHandingOff = false
            #endif
            guard stillOwned() else { return }
            if !replayingHatches {
                for (panel, freshNav) in handoff.unpinnedFreshNavs
                where tabStacks[panel] === freshNav || tabSplits[panel]?.holds(freshNav) == true {
                    prepareUnpinnedNav(freshNav)
                    guard stillOwned() else { return }
                }
            }
            if let liveTabs = NavigationTabs.of(handoff.root, presenter) {
                adoptedTablist = liveTabs.tablist.id
                let liveIDs = liveTabs.tabs.map(\.id)
                if liveIDs != handoff.offeredTabNodes {
                    presenter.session?.natives.tabNodesChanged(liveIDs)
                }
            }
            notifyAppTabSelection(routerTab)
            guard stillOwned() else { return }
            presenter.owners.publish()
            if handoff.heldInMore { syncNextTurn() }
            presenter.session?.log("hatch: the app's \(type(of: handoff.owned)) holds the tabs; the content moved after the first frame")
        }
    }
}
#endif
