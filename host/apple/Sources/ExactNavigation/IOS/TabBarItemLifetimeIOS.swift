// Protects retained `UITabBarItem`s across Exact's retiring `UITabBarController`
// handoff and teardown so later `title`/`badgeValue` writes never hit UIKit's
// dangling unowned bar reference (`swift_abortRetainUnowned` on iOS 27.2).
// Note (AGENTS.md): if app code inside `tabContainer(_:)` puts an offered item
// into a local scratch `UITabBar`, frees that bar, and writes `item.title`
// before returning to Exact, no Apple public API allows Exact to intercept
// UIKit's `UITabBarItem` setter between those two lines of app code; once
// `tabContainer(_:)` returns, Exact repairs the item before touching it.
// Focus note: `observeExplicitResign` uses public `canBecomeFirstResponder`
// queries on ancestors during handoff to distinguish explicit resigns from
// involuntary removal; if UIKit stops walking ancestors on resign, focus
// restoration tests flag the regression.
#if os(iOS) || os(tvOS)
import ObjectiveC
import UIKit
import ExactKit

private final class WeakTabBarItemBox {
    weak var item: UITabBarItem?
    init(_ item: UITabBarItem) { self.item = item }
}

private final class WeakTabBarBox {
    weak var bar: UITabBar?
    init(_ bar: UITabBar) { self.bar = bar }
}

private final class CachedTabBarList {
    var bars: [WeakTabBarBox] = []
}

private final class RetiredTabBarBox {
    var bar: UITabBar
    init(_ bar: UITabBar) { self.bar = bar }
}

struct TabBarDiscoveryResult {
    let bars: [UITabBar]
    let exhausted: Bool
    let visitedControllers: Int
    let visitedViews: Int
}

/// Associated directly onto Exact's retiring `UITabBar` or an owned standalone `UITabBar`
/// without retaining it so its lifetime is never extended. When the bar deallocates, any
/// still-live items not held by `owner`'s other live bars are rebound onto a fresh plain
/// empty offscreen `UITabBar`.
private final class RetiredTabBarDeallocGuard {
    var items: [WeakTabBarItemBox]
    weak var owner: UIViewController?
    let guardedBarID: ObjectIdentifier

    init(items: [UITabBarItem], bar: UITabBar, owner: UIViewController? = nil) {
        self.items = items.map(WeakTabBarItemBox.init)
        self.owner = owner
        self.guardedBarID = ObjectIdentifier(bar)
    }

    func merge(_ additions: [UITabBarItem], owner: UIViewController? = nil) {
        if let owner { self.owner = owner }
        items.removeAll { $0.item == nil }
        var seen = Set(items.compactMap(\.item).map(ObjectIdentifier.init))
        for item in additions where seen.insert(ObjectIdentifier(item)).inserted {
            items.append(WeakTabBarItemBox(item))
        }
    }

    deinit {
        let live = items.compactMap(\.item)
        let savedOwner = owner
        let deadBarID = guardedBarID
        guard !live.isEmpty else { return }
        let rebind = { @MainActor in
            let discovery = savedOwner.map { NavigationHost.discoverTabBars(in: $0, targetItems: live) }
            let liveBars = (discovery?.bars ?? []).filter { ObjectIdentifier($0) != deadBarID }
            let ownedIDs = NavigationHost.ownedBarItemIDs(from: liveBars)
            let needsRebind = live.filter { !ownedIDs.contains(ObjectIdentifier($0)) }
            NavigationHost.rebindRetiredTabBarItems(needsRebind)
            if let savedOwner {
                let remaining = live.filter { ownedIDs.contains(ObjectIdentifier($0)) }
                if !remaining.isEmpty {
                    let remainingIDs = Set(remaining.map(ObjectIdentifier.init))
                    NavigationHost.protectStandaloneTabBars(from: liveBars, in: savedOwner, targetIDs: remainingIDs)
                    let orderedLiveBars = liveBars.filter { !NavigationHost.isTabBarVisible($0) }
                        + liveBars.filter(NavigationHost.isTabBarVisible)
                    for bar in orderedLiveBars {
                        if let tbc = NavigationHost.builtInTabBarController(for: bar) {
                            if !NavigationHost.isModernUITabBarController(tbc),
                               let savedVCs = tbc.viewControllers, !savedVCs.isEmpty {
                                let hasHit = savedVCs.contains { $0.tabBarItem.map { remainingIDs.contains(ObjectIdentifier($0)) } == true }
                                #if os(iOS)
                                let hasMoreHit = savedVCs.count > 5
                                    && tbc.moreNavigationController.tabBarItem.map { remainingIDs.contains(ObjectIdentifier($0)) } == true
                                #else
                                let hasMoreHit = false
                                #endif
                                if hasHit || hasMoreHit {
                                    NavigationHost.rebindLegacyTabBarControllerItems(tbc)
                                }
                                continue
                            }
                            let barItemIDs = Set((bar.items ?? []).map(ObjectIdentifier.init))
                            var seenStack = Set<ObjectIdentifier>()
                            let matchingStacks = ((tbc.viewControllers ?? []) + tbc.children).filter { vc in
                                guard seenStack.insert(ObjectIdentifier(vc)).inserted,
                                      let item = vc.tabBarItem else { return false }
                                let itemID = ObjectIdentifier(item)
                                return remainingIDs.contains(itemID) && barItemIDs.contains(itemID)
                            }
                            if !matchingStacks.isEmpty { NavigationHost.reclaimTabBarItems(matchingStacks, in: tbc) }
                        } else if let savedItems = bar.items, !savedItems.isEmpty {
                            let hitItems = savedItems.filter { remainingIDs.contains(ObjectIdentifier($0)) }
                            if !hitItems.isEmpty {
                                NavigationHost.refreshStandaloneBar(bar, hitItems: hitItems)
                            }
                        }
                    }
                }
            }
        }
        if Thread.isMainThread {
            MainActor.assumeIsolated(rebind)
        } else {
            DispatchQueue.main.async { MainActor.assumeIsolated(rebind) }
        }
    }
}

private nonisolated(unsafe) var retiredTabBarsKey: UInt8 = 0
private nonisolated(unsafe) var retiredTabBarGuardKey: UInt8 = 0
private nonisolated(unsafe) var cachedTabBarsKey: UInt8 = 0

extension NavigationHost {
    static func collectTabBarItems(_ navs: [UIViewController], in container: UITabBarController) -> [UITabBarItem] {
        var items: [UITabBarItem] = []
        mergeTabBarItems(navs.compactMap(\.tabBarItem), into: &items)
        // Only collect `container.tabBar.items` on legacy `viewControllers`-backed bars: on iOS 18+
        // `UITab`-backed bars, `container.tabBar.items` are UIKit's `UITab`-owned synthetic items,
        // and strongly retaining them across `detachBuiltTabsForHandoff` pins every `UITab` alive.
        var hasModernTabs = false
        if #available(iOS 18.0, tvOS 18.0, *) { hasModernTabs = !container.tabs.isEmpty }
        if !hasModernTabs, let barItems = container.tabBar.items { mergeTabBarItems(barItems, into: &items) }
        return items
    }

    static func mergeTabBarItems(_ additions: [UITabBarItem], into items: inout [UITabBarItem]) {
        var seen = Set(items.map(ObjectIdentifier.init))
        for item in additions where seen.insert(ObjectIdentifier(item)).inserted {
            items.append(item)
        }
    }

    /// Rebind `items` onto a fresh plain `UITabBar` before running `body` so any dangling unowned
    /// bar reference left by a deallocated bar is replaced before UIKit reads `tabBarItem`.
    /// Measured on iOS 27.2 with `MallocScribble=1`: without rebinding first, `setTabs`,
    /// `setViewControllers`, or later writes trap in `swift_abortRetainUnowned`.
    static func withReboundTabBarItems(_ items: [UITabBarItem], _ body: () -> Void) {
        rebindRetiredTabBarItems(items)
        body()
    }

    /// Rebind `items` onto a fresh plain empty offscreen `UITabBar` and anchor that empty bar to
    /// `items` so externally still-live items remain crash-free without creating a retain cycle.
    static func rebindRetiredTabBarItems(_ items: [UITabBarItem]) {
        var unique: [UITabBarItem] = []
        mergeTabBarItems(items, into: &unique)
        guard !unique.isEmpty else { return }
        autoreleasepool {
            let rebind = UITabBar()
            rebind.items = unique
            rebind.layoutIfNeeded()
            rebind.selectedItem = nil
            rebind.setItems(nil, animated: false)
            rebind.setNeedsLayout()
            rebind.layoutIfNeeded()
            for item in unique {
                if let existing = objc_getAssociatedObject(item, &retiredTabBarsKey) as? RetiredTabBarBox {
                    existing.bar = rebind
                } else {
                    objc_setAssociatedObject(item, &retiredTabBarsKey, RetiredTabBarBox(rebind), .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
                }
            }
        }
    }

    static func builtInTabBarController(for bar: UITabBar) -> UITabBarController? {
        guard let tbc = bar.delegate as? UITabBarController, tbc.tabBar === bar else { return nil }
        return tbc
    }

    fileprivate static func isModernUITabBarController(_ tbc: UITabBarController) -> Bool {
        if #available(iOS 18.0, tvOS 18.0, *) { return !tbc.tabs.isEmpty }
        return false
    }

    private static func cacheStandaloneTabBars(_ bars: [UITabBar], for owner: UIViewController) {
        let standalone = bars.filter { builtInTabBarController(for: $0) == nil }
        guard !standalone.isEmpty else { return }
        let list: CachedTabBarList
        if let existing = objc_getAssociatedObject(owner, &cachedTabBarsKey) as? CachedTabBarList {
            list = existing
        } else {
            list = CachedTabBarList()
            objc_setAssociatedObject(owner, &cachedTabBarsKey, list, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
        }
        list.bars.removeAll { $0.bar == nil }
        var seen = Set(list.bars.compactMap(\.bar).map(ObjectIdentifier.init))
        for bar in standalone where seen.insert(ObjectIdentifier(bar)).inserted {
            list.bars.append(WeakTabBarBox(bar))
        }
    }

    private static func cachedStandaloneTabBars(for owner: UIViewController,
                                                under roots: [UIView]) -> [UITabBar] {
        guard let list = objc_getAssociatedObject(owner, &cachedTabBarsKey) as? CachedTabBarList else { return [] }
        list.bars.removeAll { $0.bar == nil }
        return list.bars.compactMap(\.bar).filter { bar in
            builtInTabBarController(for: bar) == nil && roots.contains { bar.isDescendant(of: $0) }
        }
    }

    static var tabBarDiscoveryCalls = 0
    static var tabBarDiscoveryVisitedViews = 0

    private static func scanTabBarViews(roots: [UIView], seenControllers: Set<ObjectIdentifier>,
                                        budget: Int, depthLimit: Int, perParentCap: Int?,
                                        targetIDs: Set<ObjectIdentifier>?,
                                        seenBars: inout Set<ObjectIdentifier>,
                                        bars: inout [UITabBar]) -> (visits: Int, exhausted: Bool) {
        func recordBar(_ bar: UITabBar) {
            if let targetIDs {
                guard (bar.items ?? []).contains(where: { targetIDs.contains(ObjectIdentifier($0)) }) else { return }
            }
            if seenBars.insert(ObjectIdentifier(bar)).inserted { bars.append(bar) }
        }
        var visited = Set<ObjectIdentifier>()
        var visits = 0
        var exhausted = false
        var queue: [(UIView, Int)] = roots.map { ($0, 0) }
        var cursor = 0
        while cursor < queue.count, visits < budget {
            let (view, depth) = queue[cursor]
            cursor += 1
            guard visited.insert(ObjectIdentifier(view)).inserted else { continue }
            visits += 1
            if let bar = view as? UITabBar { recordBar(bar) }
            guard !(view is ExactView), !(view.next is RouteController) else { continue }
            if depth > 0, let nextVC = view.next as? UIViewController,
               seenControllers.contains(ObjectIdentifier(nextVC)) {
                continue
            }
            var enqueuedForParent = 0
            for child in view.subviews {
                if let bar = child as? UITabBar {
                    recordBar(bar)
                    visited.insert(ObjectIdentifier(bar))
                    continue
                }
                guard depth < depthLimit else { exhausted = true; continue }
                if let perParentCap, enqueuedForParent >= perParentCap {
                    exhausted = true
                    continue
                }
                if queue.count - cursor < budget - visits {
                    queue.append((child, depth + 1))
                    enqueuedForParent += 1
                } else {
                    exhausted = true
                }
            }
        }
        if cursor < queue.count { exhausted = true }
        return (visits, exhausted)
    }

    /// Discover `UITabBar`s strictly inside `owner`'s own controller/view hierarchy via bounded
    /// multi-root BFS starting at `owner` (skipping Exact route subtrees). Direct `UITabBar`
    /// subviews of every visited container are always scanned before capping ordinary sibling
    /// fanout so wide non-tab subtrees cannot starve sibling bars; if the bounded scan exhausts
    /// with `targetItems`, a targeted owner-scoped lookup resolves all matching bars and clears
    /// view exhaustion when the traversal finishes within budget.
    static func discoverTabBars(in owner: UIViewController, stacks: [UIViewController] = [],
                                targetItems: [UITabBarItem] = []) -> TabBarDiscoveryResult {
        tabBarDiscoveryCalls &+= 1
        var controllers: [UIViewController] = []
        var seenControllers = Set<ObjectIdentifier>()
        var controllerQueue: [UIViewController] = [owner]
        for stack in stacks {
            if let tbc = stack.tabBarController { controllerQueue.append(tbc) }
            if #available(iOS 18.0, tvOS 18.0, *), let tbc = stack.tab?.tabBarController {
                controllerQueue.append(tbc)
            }
        }
        var controllerCursor = 0
        let controllerBudget = 64
        var controllerExhausted = false
        while controllerCursor < controllerQueue.count, controllers.count < controllerBudget {
            let vc = controllerQueue[controllerCursor]
            controllerCursor += 1
            guard !(vc is RouteController), seenControllers.insert(ObjectIdentifier(vc)).inserted else { continue }
            controllers.append(vc)
            for child in vc.children where !(child is RouteController) {
                if controllerQueue.count < controllerBudget {
                    controllerQueue.append(child)
                } else {
                    controllerExhausted = true
                }
            }
        }
        if controllerCursor < controllerQueue.count { controllerExhausted = true }
        var bars: [UITabBar] = []
        var seenBars = Set<ObjectIdentifier>()
        for vc in controllers {
            guard let tbc = vc as? UITabBarController else { continue }
            let bar = tbc.tabBar
            if seenBars.insert(ObjectIdentifier(bar)).inserted { bars.append(bar) }
        }
        let loadedRoots = controllers.compactMap(\.viewIfLoaded)
        for bar in cachedStandaloneTabBars(for: owner, under: loadedRoots) {
            if seenBars.insert(ObjectIdentifier(bar)).inserted { bars.append(bar) }
        }
        let primary = scanTabBarViews(
            roots: loadedRoots, seenControllers: seenControllers,
            budget: 256, depthLimit: 24, perParentCap: 32, targetIDs: nil,
            seenBars: &seenBars, bars: &bars
        )
        var viewExhausted = primary.exhausted
        var extraVisits = 0
        if viewExhausted, !targetItems.isEmpty {
            let fallback = scanTabBarViews(
                roots: loadedRoots, seenControllers: seenControllers,
                budget: 4096, depthLimit: 32, perParentCap: nil,
                targetIDs: Set(targetItems.map(ObjectIdentifier.init)),
                seenBars: &seenBars, bars: &bars
            )
            extraVisits = fallback.visits
            viewExhausted = fallback.exhausted
        }
        let exhausted = controllerExhausted || viewExhausted
        tabBarDiscoveryVisitedViews &+= primary.visits + extraVisits
        cacheStandaloneTabBars(bars, for: owner)
        return TabBarDiscoveryResult(bars: bars, exhausted: exhausted,
                                     visitedControllers: controllers.count, visitedViews: primary.visits)
    }

    fileprivate static func discoveredTabBars(in owner: UIViewController, stacks: [UIViewController] = [],
                                              targetItems: [UITabBarItem] = []) -> [UITabBar] {
        discoverTabBars(in: owner, stacks: stacks, targetItems: targetItems).bars
    }

    static func ownedBarItemIDs(from bars: [UITabBar], excludingBarID: ObjectIdentifier? = nil) -> Set<ObjectIdentifier> {
        var ids = Set<ObjectIdentifier>()
        for bar in bars where ObjectIdentifier(bar) != excludingBarID {
            if let tbc = builtInTabBarController(for: bar) {
                for item in bar.items ?? [] { ids.insert(ObjectIdentifier(item)) }
                if !isModernUITabBarController(tbc) {
                    for vc in tbc.viewControllers ?? [] {
                        if let item = vc.tabBarItem { ids.insert(ObjectIdentifier(item)) }
                    }
                    #if os(iOS)
                    if (tbc.viewControllers?.count ?? 0) > 5, let moreItem = tbc.moreNavigationController.tabBarItem {
                        ids.insert(ObjectIdentifier(moreItem))
                    }
                    #endif
                }
            } else {
                for item in bar.items ?? [] { ids.insert(ObjectIdentifier(item)) }
            }
        }
        return ids
    }

    static func protectStandaloneTabBars(from bars: [UITabBar], in owner: UIViewController,
                                         targetIDs: Set<ObjectIdentifier>) {
        for bar in bars {
            guard builtInTabBarController(for: bar) == nil, let barItems = bar.items, !barItems.isEmpty else { continue }
            let hitItems = targetIDs.isEmpty ? barItems : barItems.filter { targetIDs.contains(ObjectIdentifier($0)) }
            if !hitItems.isEmpty {
                protectTabBarItems(hitItems, bar: bar, owner: owner)
            }
        }
    }

    static func isTabBarVisible(_ bar: UITabBar) -> Bool {
        guard bar.window != nil, !bar.isHidden, bar.alpha > 0.01 else { return false }
        var ancestor = bar.superview
        while let current = ancestor {
            if current.isHidden || current.alpha <= 0.01 { return false }
            ancestor = current.superview
        }
        return true
    }

    /// `UITabBarItem` identities actively owned by a `UITabBarController.tabBar` inside `owner`.
    /// Includes `tbc.tabBar.items` for both legacy and `UITab`-backed controllers, plus legacy
    /// `viewControllers`' items, so live adopted items are never stolen onto an offscreen anchor.
    static func adoptedTabBarControllerItemIDs(in owner: UIViewController,
                                               stacks: [UIViewController] = []) -> Set<ObjectIdentifier> {
        var ids = Set<ObjectIdentifier>()
        for bar in discoveredTabBars(in: owner, stacks: stacks) {
            guard let tbc = builtInTabBarController(for: bar) else { continue }
            for item in bar.items ?? [] { ids.insert(ObjectIdentifier(item)) }
            if !isModernUITabBarController(tbc) {
                for vc in tbc.viewControllers ?? [] {
                    if let item = vc.tabBarItem { ids.insert(ObjectIdentifier(item)) }
                }
            }
        }
        return ids
    }

    fileprivate static func ownedBarItemIDs(in owner: UIViewController,
                                            excludingBarID: ObjectIdentifier? = nil) -> Set<ObjectIdentifier> {
        ownedBarItemIDs(from: discoveredTabBars(in: owner), excludingBarID: excludingBarID)
    }

    /// Protect `items` against a retiring `UITabBar` deallocating before `items` do by
    /// associating a non-retaining deallocation guard directly on the bar.
    static func protectTabBarItems(_ items: [UITabBarItem], of controller: UITabBarController,
                                   owner: UIViewController? = nil) {
        protectTabBarItems(items, bar: controller.tabBar, owner: owner)
    }

    static func protectTabBarItems(_ items: [UITabBarItem], bar: UITabBar, owner: UIViewController? = nil) {
        guard !items.isEmpty else { return }
        if let existing = objc_getAssociatedObject(bar, &retiredTabBarGuardKey) as? RetiredTabBarDeallocGuard {
            existing.merge(items, owner: owner)
        } else {
            let guardObj = RetiredTabBarDeallocGuard(items: items, bar: bar, owner: owner)
            objc_setAssociatedObject(bar, &retiredTabBarGuardKey, guardObj, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
        }
    }

    /// Guard standalone `UITabBar` subviews already loaded inside `owner` so removing and freeing
    /// them (for example in `didMove(toParent:)` or on handoff abort) immediately rebinds their items.
    static func protectOwnedStandaloneTabBars(in owner: UIViewController, stacks: [UIViewController] = [],
                                              extraItems: [UITabBarItem] = []) {
        var targetItems = stacks.compactMap(\.tabBarItem)
        mergeTabBarItems(extraItems, into: &targetItems)
        let targetIDs = Set(targetItems.map(ObjectIdentifier.init))
        let bars = discoveredTabBars(in: owner, stacks: stacks, targetItems: targetItems)
        protectStandaloneTabBars(from: bars, in: owner, targetIDs: targetIDs)
    }

    /// Clear `bar`'s deallocation guard once `bar` has already been emptied and every item has
    /// been reclaimed or rebound off `bar`.
    static func disarmRetiredTabBarGuard(on bar: UITabBar) {
        if let existing = objc_getAssociatedObject(bar, &retiredTabBarGuardKey) as? RetiredTabBarDeallocGuard {
            existing.items = []
        }
        objc_setAssociatedObject(bar, &retiredTabBarGuardKey, nil, .OBJC_ASSOCIATION_ASSIGN)
    }

    /// Refresh live standalone `UITabBar`s in place after item property updates (without allocating an
    /// offscreen anchor bar), refreshing hidden bars first so visible presentations keep live bindings.
    static func refreshStandaloneBarsInPlace(_ bars: [UITabBar]) {
        guard !bars.isEmpty else { return }
        let ordered = bars.filter { !isTabBarVisible($0) } + bars.filter(isTabBarVisible)
        UIView.performWithoutAnimation {
            for bar in ordered {
                guard let savedItems = bar.items, !savedItems.isEmpty else { continue }
                let savedSelected = bar.selectedItem
                bar.setItems(nil, animated: false)
                bar.setNeedsLayout()
                bar.layoutIfNeeded()
                guard (bar.items ?? []).isEmpty else { continue }
                bar.setItems(savedItems, animated: false)
                if bar.selectedItem == nil,
                   let current = bar.items,
                   current.count == savedItems.count,
                   zip(current, savedItems).allSatisfy({ $0 === $1 }) {
                    bar.selectedItem = savedSelected
                }
                bar.setNeedsLayout()
                bar.layoutIfNeeded()
            }
        }
    }

    fileprivate static func refreshStandaloneBar(_ bar: UITabBar, hitItems: [UITabBarItem]) {
        guard let savedItems = bar.items, !savedItems.isEmpty else { return }
        withReboundTabBarItems(hitItems) {
            UIView.performWithoutAnimation {
                let savedSelected = bar.selectedItem
                bar.setItems(nil, animated: false)
                bar.setNeedsLayout()
                bar.layoutIfNeeded()
                guard (bar.items ?? []).isEmpty else { return }
                bar.setItems(savedItems, animated: false)
                if bar.selectedItem == nil,
                   let current = bar.items,
                   current.count == savedItems.count,
                   zip(current, savedItems).allSatisfy({ $0 === $1 }) {
                    bar.selectedItem = savedSelected
                }
                bar.setNeedsLayout()
                bar.layoutIfNeeded()
            }
        }
    }

    /// Refresh standalone `UITabBar` subviews strictly inside `owner` that display any of `items`,
    /// guarding all candidates against dealloc and binding visible presentations last so live
    /// `title`/`badgeValue`/`image` edits stay attached to the visible bar.
    static func refreshOwnedStandaloneTabBars(in owner: UIViewController, items: [UITabBarItem],
                                              stacks: [UIViewController] = [],
                                              excludingBarID: ObjectIdentifier? = nil,
                                              bars precomputedBars: [UITabBar]? = nil) {
        guard !items.isEmpty else { return }
        let targetIDs = Set(items.map(ObjectIdentifier.init))
        let bars = precomputedBars ?? discoveredTabBars(in: owner, stacks: stacks, targetItems: items)
        var hiddenCandidates: [(bar: UITabBar, hitItems: [UITabBarItem])] = []
        var visibleCandidates: [(bar: UITabBar, hitItems: [UITabBarItem])] = []
        for bar in bars where ObjectIdentifier(bar) != excludingBarID {
            guard builtInTabBarController(for: bar) == nil,
                  let savedItems = bar.items, !savedItems.isEmpty,
                  savedItems.contains(where: { targetIDs.contains(ObjectIdentifier($0)) }) else { continue }
            let hitItems = savedItems.filter { targetIDs.contains(ObjectIdentifier($0)) }
            protectTabBarItems(hitItems, bar: bar, owner: owner)
            if isTabBarVisible(bar) {
                visibleCandidates.append((bar, hitItems))
            } else {
                hiddenCandidates.append((bar, hitItems))
            }
        }
        for (bar, hitItems) in hiddenCandidates + visibleCandidates {
            refreshStandaloneBar(bar, hitItems: hitItems)
        }
    }

    /// Reconcile `items` strictly within the accepted `owned` container in one hidden-before-visible
    /// pass across both `UITabBarController` and standalone `UITabBar` presentations, and rebind any
    /// unadopted items onto an offscreen anchor when discovery completed without truncation.
    @discardableResult
    static func reconcileAcceptedHandoffItems(_ items: [UITabBarItem], in owned: UIViewController,
                                              stacks: [UIViewController] = [],
                                              excludingBarIDs: Set<ObjectIdentifier> = []) -> (barIDs: Set<ObjectIdentifier>, complete: Bool) {
        var reconciledBarIDs = excludingBarIDs
        var all = items
        mergeTabBarItems(stacks.compactMap(\.tabBarItem), into: &all)
        guard !all.isEmpty else { return (reconciledBarIDs, true) }
        let discovery = discoverTabBars(in: owned, stacks: stacks, targetItems: all)
        let bars = discovery.bars
        let allIDs = Set(all.map(ObjectIdentifier.init))
        let adoptedIDs = ownedBarItemIDs(from: bars)
        let stackIDs = Set(stacks.map(ObjectIdentifier.init))
        protectStandaloneTabBars(from: bars, in: owned, targetIDs: allIDs)
        let orderedBars = bars.filter { !isTabBarVisible($0) } + bars.filter(isTabBarVisible)
        for bar in orderedBars {
            let barID = ObjectIdentifier(bar)
            if let tbc = builtInTabBarController(for: bar) {
                guard !reconciledBarIDs.contains(barID) else { continue }
                let modern = isModernUITabBarController(tbc)
                let matchingStacks: [UIViewController]
                if !modern {
                    matchingStacks = (tbc.viewControllers ?? []).filter { stackIDs.contains(ObjectIdentifier($0)) }
                } else {
                    let barItemIDs = Set((bar.items ?? []).map(ObjectIdentifier.init))
                    matchingStacks = stacks.filter { stack in
                        stack.tabBarItem.map { barItemIDs.contains(ObjectIdentifier($0)) } == true
                    }
                }
                if !matchingStacks.isEmpty {
                    if !modern, !tbc.isViewLoaded || bar.window == nil {
                        rebindLegacyTabBarControllerItems(tbc)
                    } else {
                        reclaimTabBarItems(matchingStacks, in: tbc)
                        #if os(iOS)
                        if !modern {
                            reclaimMoreTabBarItem(in: tbc)
                        }
                        #endif
                    }
                    reconciledBarIDs.insert(barID)
                }
            } else if let savedItems = bar.items, !savedItems.isEmpty {
                let hitItems = savedItems.filter { allIDs.contains(ObjectIdentifier($0)) }
                if !hitItems.isEmpty {
                    refreshStandaloneBar(bar, hitItems: hitItems)
                }
            }
        }
        if !discovery.exhausted {
            let unadopted = all.filter { !adoptedIDs.contains(ObjectIdentifier($0)) }
            rebindRetiredTabBarItems(unadopted)
        }
        return (reconciledBarIDs, !discovery.exhausted)
    }

    /// Rebind legacy `UITabBarController`s strictly inside `owned` that adopted any of `stacks`
    /// while Exact's retiring legacy container was still populated. Measured on iOS 27.2:
    /// clearing Exact's retiring controller severs live `tabBarItem` updates on a destination
    /// controller that adopted those stacks first, and `nav.tabBarItem` swapping alone does not
    /// re-subscribe them; cycling `setViewControllers` after detaching restores live updates.
    func rebindAdoptedTabBarControllers(in owned: UIViewController, owning stacks: [UIViewController],
                                        excluding retiring: UITabBarController, term: Int) -> Set<ObjectIdentifier> {
        let stackIDs = Set(stacks.map(ObjectIdentifier.init))
        guard !stackIDs.isEmpty else { return [] }
        var controllers: [UITabBarController] = []
        var seen = Set<ObjectIdentifier>([ObjectIdentifier(retiring)])
        var queue: [UIViewController] = [owned]
        for stack in stacks {
            if let tbc = stack.tabBarController { queue.append(tbc) }
        }
        var cursor = 0
        let controllerBudget = 64
        var visited = 0
        while cursor < queue.count, visited < controllerBudget {
            let vc = queue[cursor]
            cursor += 1
            guard !(vc is RouteController), seen.insert(ObjectIdentifier(vc)).inserted else { continue }
            visited += 1
            if let tbc = vc as? UITabBarController, !Self.isModernUITabBarController(tbc),
               let vcs = tbc.viewControllers, vcs.contains(where: { stackIDs.contains(ObjectIdentifier($0)) }) {
                controllers.append(tbc)
            }
            for child in vc.children where !(child is RouteController) && queue.count < controllerBudget {
                queue.append(child)
            }
        }
        var reboundBarIDs = Set<ObjectIdentifier>()
        for tbc in controllers {
            guard tabOwner === owned, tabOwnerTerm == term, presenter.session != nil else { break }
            guard let savedVCs = tbc.viewControllers, !savedVCs.isEmpty,
                  savedVCs.contains(where: { stackIDs.contains(ObjectIdentifier($0)) }) else { continue }
            reboundBarIDs.insert(ObjectIdentifier(tbc.tabBar))
            Self.rebindLegacyTabBarControllerItems(tbc) { [weak self] in
                guard let self else { return false }
                return self.tabOwner === owned && self.tabOwnerTerm == term && self.presenter.session != nil
            }
        }
        return reboundBarIDs
    }

    private static func expandPlaceholders(_ placeholders: [UIViewController], with replacement: [UIViewController],
                                           in live: [UIViewController]) -> [UIViewController]? {
        let placeholderIDs = Set(placeholders.map(ObjectIdentifier.init))
        guard live.contains(where: { placeholderIDs.contains(ObjectIdentifier($0)) }) else { return nil }
        let keptNonPlaceholderIDs = Set(live.filter { !placeholderIDs.contains(ObjectIdentifier($0)) }.map(ObjectIdentifier.init))
        var result: [UIViewController] = []
        var inserted = false
        for vc in live {
            if placeholderIDs.contains(ObjectIdentifier(vc)) {
                if !inserted {
                    for saved in replacement where !keptNonPlaceholderIDs.contains(ObjectIdentifier(saved)) {
                        result.append(saved)
                    }
                    inserted = true
                }
            } else {
                result.append(vc)
            }
        }
        return result
    }

    /// Rebind a legacy `UITabBarController`'s `tabBar` so subsequent `title`/`badgeValue` writes
    /// stay live and crash-free, without overwriting explicit selection or customization overrides.
    fileprivate static func rebindLegacyTabBarControllerItems(_ tbc: UITabBarController,
                                                              isStillActive: () -> Bool = { true }) {
        guard let savedVCs = tbc.viewControllers, !savedVCs.isEmpty else { return }
        let savedSelected = tbc.selectedViewController
        #if os(iOS)
        let savedCustom = tbc.customizableViewControllers
        let hadMore = savedVCs.count > 5
        let selectedMore = hadMore && savedSelected === tbc.moreNavigationController
        let savedMoreItem = hadMore ? tbc.moreNavigationController.tabBarItem : nil
        #endif
        var items = savedVCs.compactMap(\.tabBarItem)
        #if os(iOS)
        if let savedMoreItem { mergeTabBarItems([savedMoreItem], into: &items) }
        #endif
        if let barItems = tbc.tabBar.items { mergeTabBarItems(barItems, into: &items) }
        withReboundTabBarItems(items) {
            UIView.performWithoutAnimation {
                let placeholder = UIViewController()
                func restoreCustomAndMore(expectedVCs: [UIViewController]) {
                    #if os(iOS)
                    if let currentCustom = tbc.customizableViewControllers,
                       currentCustom.elementsEqual(expectedVCs, by: ===) {
                        if let savedCustom, !savedCustom.elementsEqual(savedVCs, by: ===) {
                            tbc.customizableViewControllers = savedCustom
                        } else if savedCustom == nil {
                            tbc.customizableViewControllers = nil
                        }
                    }
                    let defaultMoreItem = UITabBarItem(tabBarSystemItem: .more, tag: 0)
                    if let savedMoreItem,
                       (tbc.viewControllers?.count ?? 0) > 5,
                       let postMoreItem = tbc.moreNavigationController.tabBarItem,
                       postMoreItem !== savedMoreItem,
                       postMoreItem.badgeValue == nil,
                       postMoreItem.tag == 0,
                       postMoreItem.image == defaultMoreItem.image,
                       postMoreItem.selectedImage == defaultMoreItem.selectedImage,
                       postMoreItem.accessibilityIdentifier == defaultMoreItem.accessibilityIdentifier,
                       postMoreItem.title == nil || postMoreItem.title == defaultMoreItem.title {
                        tbc.moreNavigationController.tabBarItem = savedMoreItem
                    }
                    #endif
                }
                func recoverPlaceholders(_ placeholders: [UIViewController], seedSavedSelection: Bool = true) {
                    guard let live = tbc.viewControllers,
                          var expanded = expandPlaceholders(placeholders, with: savedVCs, in: live) else { return }
                    let placeholderIDs = Set(placeholders.map(ObjectIdentifier.init))
                    #if os(iOS)
                    let restoreMore = selectedMore
                    #else
                    let restoreMore = false
                    #endif
                    if seedSavedSelection, !restoreMore, placeholders.count == 1,
                       let sel = savedSelected, expanded.contains(where: { $0 === sel }),
                       !live.contains(where: { $0 === sel }) {
                        // Seed `sel` alongside `placeholder` before restoring `expanded` so UIKit
                        // preserves `sel` automatically even when an append-only `setViewControllers`
                        // subclass shifted index-based selection onto an appended controller, while
                        // an explicit selection override during the final `setViewControllers` still wins.
                        tbc.setViewControllers([placeholder, sel], animated: false)
                        guard isStillActive(),
                              let seeded = tbc.viewControllers,
                              expandPlaceholders([placeholder], with: savedVCs, in: seeded) != nil else {
                            return
                        }
                        if seeded.contains(where: { $0 === sel }) {
                            tbc.selectedViewController = sel
                        }
                        guard isStillActive(),
                              let postSelect = tbc.viewControllers,
                              let reexpanded = expandPlaceholders([placeholder], with: savedVCs, in: postSelect) else {
                            return
                        }
                        expanded = reexpanded
                    } else if seedSavedSelection, restoreMore, placeholders.count == 1 {
                        #if os(iOS)
                        let morePlaceholders = (0..<6).map { _ in UIViewController() }
                        tbc.setViewControllers(morePlaceholders, animated: false)
                        guard isStillActive(),
                              let seeded = tbc.viewControllers,
                              expandPlaceholders(morePlaceholders, with: savedVCs, in: seeded) != nil else {
                            return
                        }
                        if seeded.count > 5 {
                            tbc.selectedViewController = tbc.moreNavigationController
                        }
                        guard isStillActive(),
                              let postSelect = tbc.viewControllers,
                              let reexpanded = expandPlaceholders(morePlaceholders, with: savedVCs, in: postSelect) else {
                            return
                        }
                        expanded = reexpanded
                        #endif
                    }
                    guard isStillActive() else { return }
                    tbc.setViewControllers(expanded, animated: false)
                    if let currentSelected = tbc.selectedViewController, !placeholderIDs.contains(ObjectIdentifier(currentSelected)) {
                        // Preserve explicit non-placeholder selection chosen by the subclass override.
                    } else if let sel = savedSelected, tbc.viewControllers?.contains(where: { $0 === sel }) == true {
                        tbc.selectedViewController = sel
                    }
                    if isStillActive(), let currentVCs = tbc.viewControllers {
                        restoreCustomAndMore(expectedVCs: currentVCs)
                    }
                    tbc.tabBar.setNeedsLayout()
                    tbc.tabBar.layoutIfNeeded()
                }
                tbc.setViewControllers([placeholder], animated: false)
                // Always recover `tbc` if it still holds our temporary placeholder (expanding in place
                // so any controllers appended by a `setViewControllers` override are preserved).
                guard tbc.viewControllers?.count == 1, tbc.viewControllers?.first === placeholder else {
                    recoverPlaceholders([placeholder])
                    return
                }
                #if os(iOS)
                let seedNonFirst = !selectedMore
                #else
                let seedNonFirst = true
                #endif
                if seedNonFirst, let sel = savedSelected, sel !== savedVCs.first,
                   savedVCs.contains(where: { $0 === sel }) {
                    // Pre-select `sel` alongside `placeholder` before restoring `savedVCs` so UIKit
                    // preserves `sel` automatically without Exact overwriting an explicit `selectedIndex = 0`
                    // set inside a subclass's `setViewControllers(_:animated:)` override.
                    tbc.setViewControllers([placeholder, sel], animated: false)
                    guard let mid = tbc.viewControllers, mid.count == 2,
                          mid[0] === placeholder, mid[1] === sel else {
                        recoverPlaceholders([placeholder], seedSavedSelection: false)
                        return
                    }
                    tbc.selectedViewController = sel
                }
                #if os(iOS)
                if selectedMore {
                    let morePlaceholders = (0..<6).map { _ in UIViewController() }
                    tbc.setViewControllers(morePlaceholders, animated: false)
                    guard let mid = tbc.viewControllers, mid.elementsEqual(morePlaceholders, by: ===) else {
                        recoverPlaceholders(morePlaceholders, seedSavedSelection: false)
                        return
                    }
                    tbc.selectedViewController = tbc.moreNavigationController
                }
                #endif
                tbc.setViewControllers(savedVCs, animated: false)
                guard isStillActive(),
                      let currentVCs = tbc.viewControllers,
                      currentVCs.elementsEqual(savedVCs, by: ===) else { return }
                restoreCustomAndMore(expectedVCs: savedVCs)
                tbc.tabBar.setNeedsLayout()
                tbc.tabBar.layoutIfNeeded()
            }
        }
    }

    /// Reclaim `navs`'s `tabBarItem`s back into Exact's own `container.tabBar` without calling
    /// `setViewControllers`, repairing any dangling bar reference from a declined offer.
    static func reclaimTabBarItems(_ navs: [UIViewController], in container: UITabBarController) {
        let items = navs.compactMap(\.tabBarItem)
        guard !items.isEmpty else { return }
        withReboundTabBarItems(items) {
            UIView.performWithoutAnimation {
                container.viewIfLoaded?.layoutIfNeeded()
                let saved = navs.map(\.tabBarItem)
                var swapped: [(nav: UIViewController, placeholder: UITabBarItem, saved: UITabBarItem?)] = []
                for (nav, original) in zip(navs, saved) {
                    guard nav.tabBarItem === original else { continue }
                    let placeholder = UITabBarItem()
                    nav.tabBarItem = placeholder
                    swapped.append((nav, placeholder, original))
                }
                guard !swapped.isEmpty else { return }
                container.tabBar.setNeedsLayout()
                container.tabBar.layoutIfNeeded()
                for entry in swapped where entry.nav.tabBarItem === entry.placeholder {
                    entry.nav.tabBarItem = entry.saved
                }
                container.tabBar.setNeedsLayout()
                container.tabBar.layoutIfNeeded()
            }
        }
    }

    #if os(iOS)
    static func reclaimMoreTabBarItem(in container: UITabBarController) {
        guard (container.viewControllers?.count ?? 0) > 5,
              let savedMore = container.moreNavigationController.tabBarItem else { return }
        withReboundTabBarItems([savedMore]) {
            UIView.performWithoutAnimation {
                let placeholder = UITabBarItem(tabBarSystemItem: .more, tag: savedMore.tag)
                container.moreNavigationController.tabBarItem = placeholder
                container.tabBar.setNeedsLayout()
                container.tabBar.layoutIfNeeded()
                if container.moreNavigationController.tabBarItem === placeholder {
                    container.moreNavigationController.tabBarItem = savedMore
                    container.tabBar.setNeedsLayout()
                    container.tabBar.layoutIfNeeded()
                }
            }
        }
    }
    #endif

    static func observeExplicitResign(of responder: UIResponder?, selected: UIViewController?,
                                      in container: TabController?, during body: () -> Void) -> Bool {
        guard let responder, responderWindow(responder) != nil else {
            body()
            return false
        }
        #if os(iOS)
        var tabControllerExplicitQuery = false
        var nodeAncestorExplicitQuery = false
        var involuntaryRebase = false
        var leavingWindow = false
        func isStillOwnedByContainer() -> Bool {
            guard let container, let containerView = container.viewIfLoaded else { return false }
            let inView = responderIsDescendant(responder, of: containerView)
            let inParent = selected.map { $0.parent === container } ?? true
            return inView && inParent
        }
        var mounts: [(mount: PresentationMount, prev: (() -> Void)?)] = []
        func collectMounts(from vc: UIViewController?) {
            guard let vc else { return }
            if let mount = vc.viewIfLoaded as? PresentationMount {
                let prev = mount.willLeaveWindow
                mounts.append((mount, prev))
                mount.willLeaveWindow = {
                    leavingWindow = true
                    prev?()
                }
                return
            }
            if let nav = vc as? UINavigationController {
                collectMounts(from: nav.topViewController)
            } else if let split = vc as? UISplitViewController {
                for col in split.viewControllers { collectMounts(from: col) }
            } else if let plain = vc as? PlainTab {
                collectMounts(from: plain.route)
            } else {
                for child in vc.children { collectMounts(from: child) }
            }
        }
        collectMounts(from: selected)
        let prevHook = container?.onFirstResponderRebaseQuery
        let prevNodeHook = NodeView.onFirstResponderRebaseQuery
        container?.onFirstResponderRebaseQuery = { [weak responder] in
            if !leavingWindow && responder?.isFirstResponder == true && isStillOwnedByContainer() {
                if !involuntaryRebase { tabControllerExplicitQuery = true }
            } else if !nodeAncestorExplicitQuery {
                involuntaryRebase = true
            }
            prevHook?()
        }
        NodeView.onFirstResponderRebaseQuery = { [weak responder] queried in
            if let responder, queried !== responder, responderIsDescendant(responder, of: queried) {
                if !leavingWindow && responder.isFirstResponder && isStillOwnedByContainer() {
                    if !involuntaryRebase { nodeAncestorExplicitQuery = true }
                } else if !nodeAncestorExplicitQuery {
                    involuntaryRebase = true
                }
            }
            prevNodeHook?(queried)
        }
        defer {
            container?.onFirstResponderRebaseQuery = prevHook
            NodeView.onFirstResponderRebaseQuery = prevNodeHook
            for entry in mounts.reversed() { entry.mount.willLeaveWindow = entry.prev }
        }
        body()
        if responder.isFirstResponder { return false }
        if (tabControllerExplicitQuery || nodeAncestorExplicitQuery) && !involuntaryRebase { return true }
        return !leavingWindow && !involuntaryRebase && isStillOwnedByContainer()
        #else
        body()
        return false
        #endif
    }
}
#endif
