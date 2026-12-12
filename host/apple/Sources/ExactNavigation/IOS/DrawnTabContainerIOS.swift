// Minimal tab container for drawn tablists (`appearance="none"`) with more than
// five tabs (expo/exact#2494), where `UITabBarController` would otherwise place
// tabs 5+ under `moreNavigationController` and add Back/Edit chrome.
#if os(iOS) || os(tvOS)
import UIKit
import ExactKit

final class DrawnTabContainer: UIViewController {
    private(set) var controllers: [UIViewController] = []
    private(set) var selectedIndex: Int = 0
    private var visible = false
    /// Monotonic epoch incremented on controller-list mutations (`setViewControllers`, `detachRemainingControllers`).
    private var contentsEpoch: UInt64 = 0
    /// Monotonic epoch incremented on every selection or visibility transition so re-entrant callbacks supersede outer work.
    private var selectionEpoch: UInt64 = 0
    /// Monotonic epoch incremented only by explicit `select(_:)` calls (not visibility transitions).
    private var selectCallEpoch: UInt64 = 0
    /// Controllers currently being removed by an in-progress `setViewControllers(_:selected:)`.
    private var removingControllers = Set<ObjectIdentifier>()
    /// The child whose view is currently mounted in `self.view` (whether visible or offscreen).
    private weak var mountedChild: UIViewController?
    /// The child currently shown (has completed or begun its appearance transition while visible).
    private weak var presentedChild: UIViewController?
    /// A child with an open `beginAppearanceTransition(true)` awaiting `endAppearanceTransition()`.
    private weak var appearingChild: UIViewController?
    /// A child with an open `beginAppearanceTransition(false)` awaiting `endAppearanceTransition()`.
    private weak var disappearingChild: UIViewController?

    var selectedViewController: UIViewController? {
        controllers.indices.contains(selectedIndex) ? controllers[selectedIndex] : nil
    }

    override var shouldAutomaticallyForwardAppearanceMethods: Bool { false }

    #if os(iOS)
    override var childForStatusBarStyle: UIViewController? { selectedViewController }
    override var childForStatusBarHidden: UIViewController? { selectedViewController }
    override var childForHomeIndicatorAutoHidden: UIViewController? { selectedViewController }
    override var childForScreenEdgesDeferringSystemGestures: UIViewController? { selectedViewController }
    #endif

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = .clear
        mountSelected(epoch: selectionEpoch)
    }

    override func viewDidLayoutSubviews() {
        super.viewDidLayoutSubviews()
        if let child = selectedViewController, child.parent === self, child.isViewLoaded, child.view.superview === view {
            child.view.frame = view.bounds
        }
    }

    private func finishAppearing(for target: UIViewController? = nil) {
        guard let pending = appearingChild, target == nil || pending === target else { return }
        appearingChild = nil
        pending.endAppearanceTransition()
    }

    private func finishDisappearing(for target: UIViewController? = nil, keepViewIfSelected: Bool = true) {
        guard let pending = disappearingChild, target == nil || pending === target else { return }
        disappearingChild = nil
        pending.endAppearanceTransition()
        if (!keepViewIfSelected || selectedViewController !== pending),
           let rootView = viewIfLoaded, pending.viewIfLoaded?.superview === rootView {
            pending.viewIfLoaded?.removeFromSuperview()
            if mountedChild === pending, pending.viewIfLoaded?.superview !== viewIfLoaded {
                mountedChild = nil
            }
        }
    }

    override func viewWillAppear(_ animated: Bool) {
        super.viewWillAppear(animated)
        finishDisappearing()
        finishAppearing()
        visible = true
        selectionEpoch &+= 1
        let epoch = selectionEpoch
        mountSelected(epoch: epoch)
        guard selectionEpoch == epoch else { return }
        if let child = selectedViewController, child.parent === self, presentedChild !== child {
            presentedChild = child
            appearingChild = child
            child.beginAppearanceTransition(true, animated: animated)
        }
    }

    override func viewDidAppear(_ animated: Bool) {
        super.viewDidAppear(animated)
        finishAppearing()
    }

    override func viewWillDisappear(_ animated: Bool) {
        super.viewWillDisappear(animated)
        finishAppearing()
        finishDisappearing()
        visible = false
        selectionEpoch &+= 1
        if let child = presentedChild, child.parent === self {
            presentedChild = nil
            disappearingChild = child
            child.beginAppearanceTransition(false, animated: animated)
        }
    }

    override func viewDidDisappear(_ animated: Bool) {
        super.viewDidDisappear(animated)
        finishDisappearing(keepViewIfSelected: true)
    }

    func setViewControllers(_ next: [UIViewController], selected: Int) {
        let clamped = next.isEmpty ? 0 : max(0, min(selected, next.count - 1))
        contentsEpoch &+= 1
        let cEpoch = contentsEpoch
        selectionEpoch &+= 1
        let initialSelectCallEpoch = selectCallEpoch
        var seenRemoval = Set<ObjectIdentifier>()
        let toRemove = (controllers + children).filter { old in
            !next.contains(where: { $0 === old }) && seenRemoval.insert(ObjectIdentifier(old)).inserted
        }
        removingControllers = Set(toRemove.map(ObjectIdentifier.init))
        defer { if contentsEpoch == cEpoch { removingControllers.removeAll() } }
        for old in toRemove {
            finishAppearing(for: old)
            guard contentsEpoch == cEpoch else { return }
            let alreadyDisappearing = disappearingChild === old
            let wasShowing = !alreadyDisappearing && visible && old === presentedChild && old.parent === self
            if old === presentedChild { presentedChild = nil }
            if wasShowing {
                disappearingChild = old
                old.beginAppearanceTransition(false, animated: false)
                guard contentsEpoch == cEpoch else { return }
            }
            if old.parent === self {
                old.willMove(toParent: nil)
                guard contentsEpoch == cEpoch else { return }
                if old.parent === self {
                    if old.viewIfLoaded?.superview === viewIfLoaded {
                        old.viewIfLoaded?.removeFromSuperview()
                        guard contentsEpoch == cEpoch else { return }
                    }
                    if mountedChild === old { mountedChild = nil }
                    if old.parent === self {
                        old.removeFromParent()
                        guard contentsEpoch == cEpoch else { return }
                    }
                }
            } else if let rootView = viewIfLoaded, old.viewIfLoaded?.superview === rootView {
                old.viewIfLoaded?.removeFromSuperview()
                guard contentsEpoch == cEpoch else { return }
                if mountedChild === old { mountedChild = nil }
            }
            if disappearingChild === old {
                disappearingChild = nil
                old.endAppearanceTransition()
                guard contentsEpoch == cEpoch else { return }
            }
        }
        guard contentsEpoch == cEpoch else { return }
        removingControllers.removeAll()
        for child in next where child.parent !== self {
            addChild(child)
            guard contentsEpoch == cEpoch else { return }
            if child.parent === self {
                child.didMove(toParent: self)
                guard contentsEpoch == cEpoch else { return }
            }
        }
        let nestedSelected = selectCallEpoch != initialSelectCallEpoch ? selectedViewController : nil
        controllers = next
        if let nestedSelected, let idx = next.firstIndex(where: { $0 === nestedSelected }) {
            selectedIndex = idx
        } else {
            selectedIndex = clamped
        }
        if let mounted = mountedChild, !next.contains(where: { $0 === mounted }),
           let rootView = viewIfLoaded, mounted.viewIfLoaded?.superview === rootView {
            mounted.viewIfLoaded?.removeFromSuperview()
            guard contentsEpoch == cEpoch else { return }
            if mountedChild === mounted { mountedChild = nil }
        }
        let outgoing = (presentedChild ?? mountedChild).flatMap { prev in next.contains(where: { $0 === prev }) ? prev : nil }
        let outgoingWasVisible = presentedChild != nil && outgoing === presentedChild && outgoing?.parent === self
        selectionEpoch &+= 1
        let finalSEpoch = selectionEpoch
        transitionSelection(from: outgoing, outgoingWasVisible: outgoingWasVisible, to: selectedViewController, epoch: finalSEpoch)
    }

    func select(_ index: Int) {
        guard controllers.indices.contains(index), index != selectedIndex,
              controllers[index].parent === self,
              !removingControllers.contains(ObjectIdentifier(controllers[index])) else { return }
        let outgoing = presentedChild ?? mountedChild
        let outgoingWasVisible = presentedChild != nil && outgoing?.parent === self
        selectCallEpoch &+= 1
        selectionEpoch &+= 1
        let epoch = selectionEpoch
        selectedIndex = index
        transitionSelection(from: outgoing, outgoingWasVisible: outgoingWasVisible, to: selectedViewController, epoch: epoch)
    }

    private func transitionSelection(from outgoing: UIViewController?, outgoingWasVisible: Bool,
                                     to current: UIViewController?, epoch: UInt64) {
        if let outgoing, outgoing !== current {
            finishAppearing(for: outgoing)
            guard selectionEpoch == epoch else { return }
            if presentedChild === outgoing { presentedChild = nil }
            let wasShowing = visible && outgoingWasVisible && outgoing.parent === self
            if wasShowing {
                disappearingChild = outgoing
                outgoing.beginAppearanceTransition(false, animated: false)
                guard selectionEpoch == epoch else { return }
            }
            if disappearingChild === outgoing {
                if visible {
                    finishDisappearing(for: outgoing, keepViewIfSelected: true)
                    guard selectionEpoch == epoch else { return }
                }
            } else if !wasShowing, selectedViewController !== outgoing,
                      let rootView = viewIfLoaded, outgoing.viewIfLoaded?.superview === rootView {
                outgoing.viewIfLoaded?.removeFromSuperview()
                if mountedChild === outgoing { mountedChild = nil }
                guard selectionEpoch == epoch else { return }
            }
        } else if visible, let pendingOut = disappearingChild {
            // A nested `select(_:)` triggered inside `outgoing.viewWillDisappear` while visible
            // closes the already-begun disappearance before beginning any incoming appearance transition.
            finishDisappearing(for: pendingOut, keepViewIfSelected: true)
            guard selectionEpoch == epoch else { return }
        }
        if isViewLoaded, visible || disappearingChild == nil, selectedViewController === current, let current, current.parent === self {
            mountSelected(epoch: epoch)
            guard selectionEpoch == epoch, selectedViewController === current, current.parent === self else { return }
            let showCurrent = visible && presentedChild !== current
            if showCurrent {
                finishAppearing()
                guard selectionEpoch == epoch, selectedViewController === current, current.parent === self else { return }
                presentedChild = current
                appearingChild = current
                current.beginAppearanceTransition(true, animated: false)
                guard selectionEpoch == epoch else { return }
                finishAppearing(for: current)
            }
        }
        refreshSystemChrome()
    }

    private func mountSelected(epoch: UInt64) {
        guard isViewLoaded, let child = selectedViewController, child.parent === self else { return }
        let childView = child.view!
        // Re-check selection and containment after loading `child.view` because `viewDidLoad`
        // may synchronously select another tab or reparent `child` into an app container.
        guard selectionEpoch == epoch, isViewLoaded, selectedViewController === child, child.parent === self else { return }
        if let previous = mountedChild, previous !== child, disappearingChild !== previous,
           previous.viewIfLoaded?.superview === view {
            previous.viewIfLoaded?.removeFromSuperview()
            guard selectionEpoch == epoch, isViewLoaded, selectedViewController === child, child.parent === self else { return }
        }
        // Record `mountedChild` before insertion so re-entrant `didMoveToSuperview()` callbacks see
        // `child` as the active mounted view and clean it up cleanly.
        mountedChild = child
        if childView.superview !== view {
            childView.frame = view.bounds
            childView.autoresizingMask = [.flexibleWidth, .flexibleHeight]
            view.addSubview(childView)
            if selectionEpoch != epoch || selectedViewController !== child || child.parent !== self {
                if selectedViewController !== child, disappearingChild !== child, childView.superview === view {
                    childView.removeFromSuperview()
                    if mountedChild === child { mountedChild = nil }
                }
                return
            }
        } else if childView.frame != view.bounds {
            childView.frame = view.bounds
        }
        if childView.superview === view, selectedViewController === child, child.parent === self {
            mountedChild = child
        } else if mountedChild === child {
            mountedChild = nil
        }
    }

    func detachRemainingControllers() {
        contentsEpoch &+= 1
        let cEpoch = contentsEpoch
        selectionEpoch &+= 1
        finishAppearing()
        guard contentsEpoch == cEpoch else { return }
        finishDisappearing(keepViewIfSelected: false)
        guard contentsEpoch == cEpoch else { return }
        presentedChild = nil
        mountedChild = nil
        removingControllers.removeAll()
        var seenRemaining = Set<ObjectIdentifier>()
        let remaining = (controllers + children).filter { seenRemaining.insert(ObjectIdentifier($0)).inserted }
        controllers = []
        selectedIndex = 0
        let rootView = viewIfLoaded
        for child in remaining {
            if child.parent === self {
                child.willMove(toParent: nil)
                guard contentsEpoch == cEpoch else { return }
                guard child.parent === self else { continue }
                if let rootView, child.viewIfLoaded?.superview === rootView {
                    child.viewIfLoaded?.removeFromSuperview()
                    guard contentsEpoch == cEpoch else { return }
                }
                if child.parent === self {
                    child.removeFromParent()
                    guard contentsEpoch == cEpoch else { return }
                }
            } else if let rootView, child.viewIfLoaded?.superview === rootView {
                child.viewIfLoaded?.removeFromSuperview()
                guard contentsEpoch == cEpoch else { return }
            }
        }
    }

    private func refreshSystemChrome() {
        #if os(iOS)
        setNeedsStatusBarAppearanceUpdate()
        setNeedsUpdateOfHomeIndicatorAutoHidden()
        setNeedsUpdateOfScreenEdgesDeferringSystemGestures()
        #endif
    }
}

extension NavigationHost {
    /// Offer a cold-launched or deferred `DrawnTabContainer` to `tabContainer`
    /// (six+ authored tabs with `appearance="none"`).
    func prepareDrawnTabContainerHandoff(_ retiring: DrawnTabContainer, natives: any NativeModuleHosting) -> TabContainerHandoff? {
        guard !tabContainerAsked, natives.hasTabContainerHatch, !tabHandoff.asking,
              presenter.modalHost.routes.isEmpty, !presenter.modalHost.inTransition, presentedNavigations.isEmpty,
              let root = self.container, let tabs = NavigationTabs.of(root, presenter),
              let parent = retiring.parent else { return nil }
        let installGen = tabHandoff.generation
        let offeredNavs = tabPanels.compactMap { tabStacks[$0] }
        var priorItems = offeredNavs.compactMap(\.tabBarItem)
        tabHandoff.priorItems = priorItems
        tabContainerAsked = true
        releaseRowStacks()
        guard tabOwner === retiring, self.container === root, tabHandoff.generation == installGen else {
            siblings.rowStacksHeld = false
            tabHandoff.priorItems = []
            return nil
        }
        let offeredSelected = routerTab
        let offeredTabNodes = tabs.tabs.map(\.id)
        let savedFirstResponder = Self.findFirstResponder(in: retiring.selectedViewController)
        let preAskSceneResponder = Self.findFirstResponderInScene(of: retiring.viewIfLoaded?.window)
        var owned: UIViewController?
        autoreleasepool {
            owned = askTabContainer(tabs, selected: offeredSelected)
        }
        func mergeOfferedItems() -> [UITabBarItem] {
            var all = priorItems
            Self.mergeTabBarItems(offeredNavs.compactMap(\.tabBarItem), into: &all)
            Self.mergeTabBarItems(tabPanels.compactMap { tabStacks[$0]?.tabBarItem }, into: &all)
            return all
        }
        guard let owned else {
            siblings.rowStacksHeld = false
            tabHandoff.priorItems = []
            guard tabOwner === retiring, self.container === root, tabHandoff.generation == installGen else {
                Self.rebindRetiredTabBarItems(mergeOfferedItems())
                return nil
            }
            let postAskResponder = Self.findFirstResponderInScene(of: retiring.viewIfLoaded?.window)
            let callbackResponder: UIResponder? = (postAskResponder != nil
                && postAskResponder !== preAskSceneResponder
                && !(postAskResponder is ExactView)) ? postAskResponder : nil
            let responderStolen = savedFirstResponder.map { !Self.responderIsDescendant($0, of: retiring.view) } == true
            let responderStillFocused = savedFirstResponder?.isFirstResponder == true
            var navs = tabPanels.compactMap { tabStacks[$0] }
            var hadUnpinned = false
            var unpinnedNewNavs: [UINavigationController] = []
            if #available(iOS 18.0, tvOS 18.0, *), navs.contains(where: { $0.tab != nil }) {
                detachForeignTabAssociations(navs, excluding: nil)
                guard tabOwner === retiring, self.container === root, tabHandoff.generation == installGen else {
                    Self.rebindRetiredTabBarItems(mergeOfferedItems())
                    return nil
                }
                for (panel, nav) in zip(tabPanels, navs) where nav.tab != nil {
                    guard let entry = unpinSingleStack(panel: panel, old: nav, expectedGen: installGen) else {
                        if tabHandoff.generation != installGen || tabOwner !== retiring {
                            Self.rebindRetiredTabBarItems(mergeOfferedItems())
                            return nil
                        }
                        continue
                    }
                    retireUnpinnedOriginal(entry)
                    guard tabOwner === retiring, self.container === root, tabHandoff.generation == installGen else {
                        Self.rebindRetiredTabBarItems(mergeOfferedItems())
                        return nil
                    }
                    unpinnedNewNavs.append(contentsOf: entry.replacementNavs)
                    hadUnpinned = true
                }
                if hadUnpinned { navs = tabPanels.compactMap { tabStacks[$0] } }
            }
            let hadStolen = detachStolenStacks(navs, in: retiring)
            guard tabOwner === retiring, self.container === root, tabHandoff.generation == installGen else {
                Self.rebindRetiredTabBarItems(mergeOfferedItems())
                return nil
            }
            var rebindItems = priorItems
            Self.mergeTabBarItems(offeredNavs.compactMap(\.tabBarItem), into: &rebindItems)
            Self.mergeTabBarItems(navs.compactMap(\.tabBarItem), into: &rebindItems)
            Self.rebindRetiredTabBarItems(rebindItems)
            guard tabOwner === retiring, self.container === root, tabHandoff.generation == installGen,
                  presenter.session != nil else { return nil }
            let selectedMissing = navs.indices.contains(routerTab)
                && navs[routerTab].viewIfLoaded?.isDescendant(of: retiring.view) != true
            let missingChild = navs.contains { $0.parent !== retiring }
            if hadStolen || hadUnpinned || selectedMissing || missingChild || retiring.controllers.count != navs.count {
                retiring.setViewControllers(navs, selected: routerTab)
                let responderToRestore = callbackResponder ?? ((responderStolen || responderStillFocused) ? savedFirstResponder : nil)
                if let responder = responderToRestore, !responder.isFirstResponder,
                   Self.responderWindow(responder) != nil, responder.canBecomeFirstResponder,
                   callbackResponder != nil || Self.responderIsDescendant(responder, of: retiring.view) {
                    responder.becomeFirstResponder()
                }
            }
            if !replayingHatches {
                for newNav in unpinnedNewNavs {
                    guard tabOwner === retiring, self.container === root, tabHandoff.generation == installGen else { break }
                    prepareUnpinnedNav(newNav)
                }
            }
            return nil
        }
        tabHandoff.pendingAppContainer = true
        guard tabOwner === retiring, self.container === root, tabHandoff.generation == installGen else {
            abortTabContainerHandoff(natives, discarding: owned, items: mergeOfferedItems(), stacks: offeredNavs)
            return nil
        }
        priorItems = mergeOfferedItems()
        tabHandoff.priorItems = priorItems
        detachFromParent(retiring)
        guard tabOwner === retiring, self.container === root, tabHandoff.generation == installGen else {
            abortTabContainerHandoff(natives, discarding: owned, items: mergeOfferedItems(), stacks: offeredNavs)
            return nil
        }
        tabHandoff.priorItems = []
        tabOwner = owned
        tabHandoff.pendingAppContainer = false
        let term = tabOwnerTerm
        tabHandoff.lastDeliveredTab = (term, offeredSelected)
        retiring.detachRemainingControllers()
        var reconciledBarIDs = Set<ObjectIdentifier>()
        if tabOwnerTerm == term, tabOwner === owned, presenter.session != nil {
            reconciledBarIDs = Self.reconcileAcceptedHandoffItems(priorItems, in: owned, stacks: tabPanels.compactMap { tabStacks[$0] }).barIDs
        } else {
            Self.rebindRetiredTabBarItems(priorItems)
        }
        return TabContainerHandoff(owned: owned, retiring: retiring, parent: parent, root: root,
                                   heldInMore: false, offeredSelected: offeredSelected,
                                   offeredTabNodes: offeredTabNodes, unpinnedFreshNavs: [],
                                   reconciledBarIDs: reconciledBarIDs, term: term)
    }
}
#endif
