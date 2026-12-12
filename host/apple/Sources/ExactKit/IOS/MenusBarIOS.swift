// @ref LLP 1021 D3 — a bar item's popover on iOS: a menu (or a
// confirmation) is the item's pull-down; any other popover opens as itself,
// lifted and anchored on the item.
#if os(iOS) || os(tvOS)
import UIKit

extension MenuHost {
    /// Whether a bar item opening `target` is its pull-down (LLP 1021 D3):
    /// a menu-shaped popover that may be the platform's menu, or a confirmation.
    package func pullsDown(_ target: NodeView) -> Bool { (target.platformMayDismiss && target.menuShaped) || isConfirmation(target) }
    /// Whether a bar item opening `target` opens a menu of rows, which UIKit opens only from a touch on the item,
    /// rather than a confirmation that its rows present
    package func opensMenu(_ target: NodeView) -> Bool { target.platformMayDismiss && target.menuShaped && !isConfirmation(target) }
    #if os(iOS)
    /// How a hosted iOS bar button presents what it invokes (`BarHosted`,
    /// `HeaderShape`, `MenusBarIOS`), decided once from the invoker's
    /// menu-owning control so menu setup, spring eligibility, and activation
    /// agree (LLP 1094.002 D5).
    package enum HostedBarPresentation: Equatable { case none, menu, confirmation, popover }

    /// Whether `MenuHost.sync` assigns a native `UIMenu` control (`NativeButtonIOS`
    /// or `MenuButton`) to `node` for `pop`: shared by `sync` and `ownsMenuControl`.
    func wantsMenuControl(_ node: NodeView, target pop: NodeView) -> Bool {
        guard pop.platformMayDismiss, !isConfirmation(pop) else { return false }
        if node.isNativeButton { return pop.props["accessibilityRole"] == "menu" }
        return pop.menuShaped
            || (overlays[node.id] as? MenuButton)?.isPresentingMenu == true
            || (pop.props["accessibilityRole"] == "menu" && pop.menuRows.isEmpty)
    }

    /// Whether `node`'s menu-owning control owns a native `UIMenu` for `pop`,
    /// falling back to `wantsMenuControl` only when `ExactEnv.agentPaints` omits
    /// UIKit menu controls or a newly lifted native button awaits `syncShown`.
    func ownsMenuControl(_ node: NodeView, target pop: NodeView) -> Bool {
        guard pop.platformMayDismiss, !isConfirmation(pop) else { return false }
        if !ExactEnv.agentPaints {
            if node.isNativeButton {
                if let native = nativeMenus[node.id] { return native.popover === pop && native.menu != nil }
                guard presenter?.controls.controls[node.id] == nil, agentOpen[pop.id] == nil else { return false }
                return pop.props["accessibilityRole"] == "menu"
            }
            return (overlays[node.id] as? MenuButton).map { $0.popover === pop && $0.menu != nil } ?? false
        }
        return wantsMenuControl(node, target: pop)
    }

    /// Single hosted presentation decision for an iOS bar button (`BarHosted`,
    /// `HeaderShape.Item`, `openHostedBarMenu`; LLP 1094.002 D5).
    package func hostedBarPresentation(of node: NodeView) -> HostedBarPresentation {
        guard let invocation = presenter?.invocation(of: node), invocation.opensPopover else { return .none }
        let pop = invocation.target
        if isConfirmation(pop) { return .confirmation }
        return ownsMenuControl(node, target: pop) ? .menu : .popover
    }
    /// Whether `source` opens `pop` as UIKit's menu when the agent does not
    /// paint it (`sync`): a native button in the page its `role="menu"`
    /// popover, and any other invoker, a bar item included, its menu-shaped
    /// one, as its pull-down. A bar item is one whichever chrome draws it.
    func platformMenu(_ pop: NodeView, from source: NodeView) -> Bool {
        guard pop.platformMayDismiss, let presenter, !isConfirmation(pop), presenter.invocation(of: source)?.target === pop else { return false }
        return source.isNativeButton && !presenter.navigation.standsForBarItem(source) ? pop.props["accessibilityRole"] == "menu" : pop.menuShaped
    }
    /// Whether `node`'s agent tap stands in for UIKit's `UIMenu` (a row inside a
    /// painted substitute menu or an in-page pull-down opener), which carries no touch.
    func usesPlatformMenuPress(_ node: NodeView, pressing target: NodeView? = nil) -> Bool {
        if agentOpen.values.contains(where: { $0.substitutesMenu && $0.popover.map { node.isDescendant(of: $0) } == true }) { return true }
        guard let target, let source = invoker(from: node), let invocation = presenter?.invocation(of: source),
              invocation.opens, platformMenu(invocation.target, from: source) else { return false }
        return target === source || !target.isDescendant(of: source)
    }
    #endif
    /// UIKit's bar item says nothing of its menu's life (`UIBarButtonItem`
    /// has a `menu` and no delegate), so a bar pull-down's `toggle` follows
    /// what public API shows (LLP 1021, "A bar item's pull-down";
    /// expo/exact#1462). It opens as UIKit reads its rows. It closes at a
    /// pick, at a touch on the app's views (`lightDismiss`), at
    /// `hidePopover` or another auto popover's showing (`agentShow`), when
    /// its button stops opening it from the bar (`endLeftBarMenu`), and when
    /// the next pull-down opens, which is where a close by Escape or
    /// VoiceOver's escape gesture is reported: nothing public reports those.
    /// A close seen here is reported as UIKit begins to dismiss the menu.
    ///
    /// `afterClose`: a close was reported in this turn, which the open
    /// follows on the next, so the two are not coalesced into one event.
    func barMenuOpened(_ pop: NodeView, from invoker: NodeView, in bar: @escaping () -> UIView?, afterClose: Bool, token: UInt64 = 0) {
        let kind = pop.popoverKind ?? .auto
        let stack: PopoverStack? = kind == .manual ? nil : prepareShow(pop, kind: kind, source: invoker, name: pop.props["id"])?.stack ?? (kind == .hint ? .hint : .auto)
        opened += 1
        let menu = BarMenu(popover: pop, invoker: invoker, bar: bar, order: opened, stack: stack, presentationToken: token)
        barMenu = menu
        guard afterClose else { presenter?.popoverEvents.changed(pop, open: true); return }
        DispatchQueue.main.async { [weak self, weak menu] in
            guard let self, let menu, self.barMenu === menu, let pop = menu.popover else { return }
            self.presenter?.popoverEvents.changed(pop, open: true)
        }
    }
    /// `dismissing`: the app closed it (`hidePopover`, another popover
    /// shown, its button gone), so UIKit's menu is dismissed here, through
    /// the interactions of the views its item may be in (`dismissMenus`).
    /// False when no pull-down was open.
    @discardableResult func barMenuClosed(dismissing: Bool = false, closeDependents: Bool = true) -> Bool {
        guard let menu = barMenu else { return false }
        let deps: [UInt32]
        if closeDependents, menu.stack != nil, let pop = menu.popover {
            let open = stacked()
            deps = PopoverStacks.closeDependents(of: pop.id, in: stackItems(open), nestedIn: { self.isNested($0, in: $1, open: open) })
        } else {
            deps = []
        }
        barMenu = nil
        kept.end(.bar(menu.presentationToken))
        if !deps.isEmpty { closeByIDs(deps) }
        if recordsGiven { presentedMenu = [:] }
        if dismissing, let bar = menu.bar() { Self.dismissMenus(of: bar) }
        if let pop = menu.popover, live(pop) { presenter?.popoverEvents.changed(pop, open: false) }
        return true
    }
    /// After a batch: a pull-down whose button the bar no longer shows as
    /// an item with a menu, or that no longer opens it, is closed.
    func endLeftBarMenu() {
        guard let menu = barMenu else { return }
        guard let presenter, let invoker = menu.invoker, live(invoker), eligible(invoker, inBar: true),
              presenter.navigation.shownBarItem(invoker.id)?.menu != nil, let pop = menu.popover,
              let invocation = presenter.invocation(of: invoker), invocation.opens, invocation.target === pop else { barMenuClosed(dismissing: true); return }
    }
    /// UIKit can draw a bar's items beside it, in the view of its controller
    /// or of the tab bar controller that holds it, as on a closed iPhone Duo
    /// (iOS 27.1): any view there that does not hold the page.
    /// `UIContextMenuInteraction.dismissMenu()` dismisses only a menu its
    /// interaction presents.
    private static func dismissMenus(of bar: UIView) {
        for interaction in menuInteractions(of: bar) { interaction.dismissMenu() }
    }
    /// The interactions that may show the menu of an item in `bar`: its own
    /// views' and those beside it (`dismissMenus`).
    static func menuInteractions(of bar: UIView) -> [UIContextMenuInteraction] {
        let controller = (bar as? UINavigationBar)?.delegate as? UINavigationController, page = controller?.topViewController?.viewIfLoaded
        let beside = [controller, controller?.tabBarController].compactMap { $0?.viewIfLoaded }.flatMap(\.subviews)
        func found(in view: UIView) -> [UIContextMenuInteraction] { view.interactions.compactMap { $0 as? UIContextMenuInteraction } + view.subviews.flatMap(found) }
        return ([bar] + beside).filter { page?.isDescendant(of: $0) != true }.flatMap(found)
    }
    /// A bar item's popover that is no menu, opened (or closed, a second
    /// tap) from the item as a native button in the page opens one: lifted,
    /// anchored on the item (`lift`). False when the item is ineligible or
    /// names nothing it opens now.
    package func openFromBar(_ node: NodeView) -> Bool {
        guard let presenter, eligible(node, inBar: true), let invocation = presenter.invocation(of: node), invocation.opens,
              !isConfirmation(invocation.target), let name = invocation.target.props["id"] else { return false }
        let targetRef = NodeRef(wrappedValue: invocation.target)
        // Open before the tap's light dismiss, which would close it first.
        let open = isOpen(invocation.target)
        if open, invocation.action == .show { return true }
        lightDismiss(node)
        if open { drop(invocation.target.id) } else {
            guard let target = targetRef.wrappedValue, live(target), target.props["id"] == name else { return false }
            agentShow(target, named: name, from: node.id, invoked: true)
        }
        return true
    }

    /// Opens a hosted bar button's popover or confirmation when UIKit's spring loading or overflow activates a hosted button
    /// that only opens one (LLP 1094.002 D5). One whose control owns a native menu does not open painted.
    package func openHostedBarMenu(_ node: NodeView) -> Bool {
        guard let presenter, eligible(node, inBar: true), let invocation = presenter.invocation(of: node), invocation.opens else { return false }
        #if os(iOS)
        switch hostedBarPresentation(of: node) {
        case .confirmation:
            return openConfirmation(from: node, popover: invocation.target, modal: invocation.action == .showModal, dispatchPress: false)
        case .popover:
            return openFromBar(node)
        case .menu, .none:
            return false
        }
        #else
        if isConfirmation(invocation.target) {
            return openConfirmation(from: node, popover: invocation.target, modal: invocation.action == .showModal, dispatchPress: false)
        }
        return openFromBar(node)
        #endif
    }
    /// Under the agent's painted popovers and UIKit's bars (`--chrome
    /// platform`), the tap of a bar item whose button opens a menu: what a
    /// finger opens is UIKit's pull-down, which no public API opens, so its
    /// popover opens painted under the bar, as a content invoker's does, and
    /// `tap <row>` presses a row as the pull-down's action does (LLP
    /// 1116.020 D6). A confirmation it names presents as the pull-down's
    /// provider presents it. Nil when the agent shows UIKit's menus instead
    /// (`--touch platform`: a real touch opens them); false when it opens
    /// nothing now.
    package func agentOpen(barItem node: NodeView) -> Bool? {
        guard ExactEnv.agentPaints, let presenter else { return nil }
        guard eligible(node, inBar: true), let invocation = presenter.invocation(of: node), invocation.opens else { return false }
        let target = invocation.target
        if isConfirmation(target) {
            return openConfirmation(from: nil, popover: target, modal: invocation.action == .showModal, dispatchPress: false)
        }
        guard let name = target.props["id"] else { return false }
        let targetRef = NodeRef(wrappedValue: target)
        lightDismiss(node)
        guard let current = targetRef.wrappedValue, live(current), current.props["id"] == name else { return false }
        if !isOpen(current) { agentShow(current, named: name, from: node.id, invoked: true) } else { drop(current.id) }
        return true
    }
}

/// The popover a bar item's pull-down shows while UIKit shows it, the bar
/// button that opened it, and the bar it is in.
final class BarMenu {
    @NodeRef var popover: NodeView? = nil
    @NodeRef var invoker: NodeView? = nil
    let bar: () -> UIView?
    let order: Int
    let stack: PopoverStack?
    let presentationToken: UInt64
    init(popover: NodeView, invoker: NodeView, bar: @escaping () -> UIView?, order: Int, stack: PopoverStack?, presentationToken: UInt64 = 0) {
        self.popover = popover; self.invoker = invoker; self.bar = bar; self.order = order; self.stack = stack; self.presentationToken = presentationToken
    }
}
#endif
