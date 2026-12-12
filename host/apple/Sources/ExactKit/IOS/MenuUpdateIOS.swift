// A menu that stays open at a pick (`keepsMenuPresented`) shows what the pick
// changed, as a hand-built UIKit menu with `keepsMenuPresented` rows updates
// its checkmarks through `UIContextMenuInteraction.updateVisibleMenu(_:)`.
// UIKit redraws the menu only for new elements, so the open menu is built again
// from its rows and given back whole; its open submenus are found again by
// their identifiers (`submenuIdentifier`), which keeps them open.
#if os(iOS) || os(tvOS)
import ExactCore
import UIKit

/// The menu `items(of:)` last built per presentation instance: its popover,
/// the invoker or source it opened from, whether a row of it stays open at a
/// pick, and its shape, which a rebuild compares so that a batch that changed
/// none of its rows leaves the open menu as it is.
final class KeptMenu {
    enum Presentation: Hashable {
        case context(ObjectIdentifier)
        case bar(UInt64)
        case button(ObjectIdentifier, UInt64)
        case direct
    }
    struct Entry {
        @NodeRef var popover: NodeView? = nil
        @NodeRef var opener: NodeView? = nil
        var keeps = false
        var shape: [String] = []
    }
    private var entries: [Presentation: Entry] = [:]
    private var building: Presentation = .direct
    private var nextBar: UInt64 = 0
    var popover: NodeView? { entries[building]?.popover }
    var opener: NodeView? { entries[building]?.opener }
    var keeps: Bool {
        get { entries.values.contains(where: \.keeps) }
        set { entries[building]?.keeps = newValue }
    }
    var shape: [String] {
        get { entries[building]?.shape ?? [] }
        set { entries[building]?.shape = newValue }
    }
    var notedShapes: [UInt32: String] = [:]
    var syncOwed = true
    var syncedFlatPromoted = -1
    #if os(iOS)
    /// Pull-down buttons presenting a menu, each noted as its `isPresentingMenu` changes.
    let presentingPullDowns = NSHashTable<UIButton>.weakObjects()
    func notePullDown(_ button: UIButton, presenting: Bool) {
        if presenting { presentingPullDowns.add(button) } else { presentingPullDowns.remove(button) }
    }
    #endif
    #if DEBUG
    package var syncCount = 0
    #endif
    func nextBarToken() -> UInt64 { nextBar &+= 1; return nextBar }
    func start(_ pop: NodeView, opener: NodeView?, presentation: Presentation? = nil) {
        let key = presentation ?? .direct
        building = key
        var entry = Entry()
        entry.popover = pop; entry.opener = opener
        entries[key] = entry
    }
    func end(_ presentation: Presentation) {
        entries.removeValue(forKey: presentation)
    }
    func reset() {
        entries.removeAll()
        building = .direct
        syncOwed = true
    }
    var keptEntries: [(Presentation, Entry)] {
        entries.compactMap { $0.value.keeps ? ($0.key, $0.value) : nil }
    }
}

extension MenuHost {
    /// Whether active or pending menu/dialog/context-menu state requires `sync()`
    /// even on a list row-fill batch that touches no menu nodes (expo/exact#2895)
    /// or an empty batch (expo/exact#3189).
    var needsBatchSync: Bool {
        guard let presenter else { return false }
        let surface = presenter.modals.coordinateView ?? presenter.documentHost
        if touchObserver?.view !== surface || confirmation != nil || !pendingConfirmations.isEmpty || !agentOpen.isEmpty
            || kept.keeps || presenter.dialogs.top != nil || presenter.dialogs.inTransition || !presenter.dialogs.presented.isEmpty {
            return true
        }
        #if os(iOS)
        if barMenu != nil || context.needsBatchSync || kept.presentingPullDowns.anyObject != nil { return true }
        #endif
        return false
    }

    func prepareBatch(_ batch: Batch, languageChanged: Bool) -> Bool {
        let empty = batch.ops.isEmpty && !languageChanged && !batch.replacesTree && !batch.splitChanged && !batch.facts
            && batch.rides.isEmpty && batch.rootTabs == nil && batch.segmentGroups == nil && batch.routeInspectors == nil
            && (batch.controlReads?.isEmpty ?? !batch.controls)
        if !empty || presenter?.flightHost.isEmpty == false { kept.syncOwed = true }
        return empty
    }

    func runBatchPass(needed: Bool, empty: Bool, outermost: Bool) -> Bool {
        guard let presenter else { return needed }
        if !presenter.flightHost.isEmpty { kept.syncOwed = true }
        let wasInFlight = empty && (focus.suspendedForPresentation || needsBatchSync)
        guard needed || (empty && (kept.syncOwed || wasInFlight || presenter.flats.promoted != kept.syncedFlatPromoted)) else { return false }
        kept.syncOwed = false
        ApplyProfile.time("pass.menus") { sync(); updateKeptMenu() }
        kept.syncedFlatPromoted = presenter.flats.promoted
        if !outermost || !empty || wasInFlight || !presenter.flightHost.isEmpty
            || focus.suspendedForPresentation || needsBatchSync {
            kept.syncOwed = true
        }
        return true
    }

    /// The identifier of the top of every menu Exact gives UIKit, so an
    /// update leaves a menu UIKit made itself (a bar's Back history) alone.
    static let menuIdentifier = UIMenu.Identifier("exact.menu")

    /// A pull-down's rows as its menu shows them. Under a heading outside a bar
    /// the first untitled section's rows are the heading's own, since UIKit
    /// draws an inline section's title only over rows of its own.
    func shown(_ items: [UIMenuElement], of target: NodeView, heading: String, headed: Bool) -> [UIMenuElement] {
        if recordsGiven, !heading.isEmpty { givenHeaders[target.id, default: []].insert(heading) }
        guard headed, let first = items.first as? UIMenu, first.options.contains(.displayInline), first.title.isEmpty else { return items }
        return first.children + items.dropFirst()
    }

    /// After a batch: the open menu with a row that stays open, built again
    /// and given to UIKit when its rows changed. An invoker or source that no
    /// longer opens it leaves it alone, as `sync` has already dismissed it.
    func updateKeptMenu() {
        #if os(iOS)
        for (token, entry) in kept.keptEntries {
            guard let pop = entry.popover, let opener = entry.opener, live(pop),
                  let shown = keptPresentation(of: pop, from: opener, token: token) else { continue }
            let before = entry.shape
            let items = self.shown(items(of: pop, opener: opener, presentation: token), of: pop, heading: shown.heading, headed: shown.headed)
            guard kept.shape != before else { continue }
            let children = shown.headed ? [UIMenu(title: shown.heading, options: .displayInline, children: items)] : items
            var submenus: [UIMenu.Identifier: UIMenu] = [:]
            func index(_ elements: [UIMenuElement]) {
                for case let menu as UIMenu in elements { submenus[menu.identifier] = menu; index(menu.children) }
            }
            index(children)
            for interaction in shown.interactions {
                interaction.updateVisibleMenu { Self.updated($0, children: children, submenus: submenus) }
            }
        }
        #endif
    }

    #if os(iOS)
    /// Where the menu of `pop` opened from `opener` for `token` shows now: the
    /// interactions that may show it, and the heading its rows are under.
    private func keptPresentation(of pop: NodeView, from opener: NodeView, token: KeptMenu.Presentation) -> (interactions: [UIContextMenuInteraction], heading: String, headed: Bool)? {
        func openButton(matching target: (ObjectIdentifier, UInt64)?) -> UIButton? {
            if let native = nativeMenus[opener.id], native.isMenuOpen, native.popover === pop,
               target.map({ ObjectIdentifier(native) == $0.0 && native.presentationGeneration == $0.1 }) ?? true {
                return native
            }
            return opener.subviews.lazy.compactMap { $0 as? MenuButton }.first { button in
                button.isMenuOpen && button.popover === pop
                    && (target.map { ObjectIdentifier(button) == $0.0 && button.presentationGeneration == $0.1 } ?? true)
            }
        }
        switch token {
        case .context(let id):
            return context.keptInteraction(showing: pop, from: opener, token: id).map { ([$0], "", false) }
        case .bar(let id):
            guard barMenu?.presentationToken == id, barMenu?.popover === pop, barMenu?.invoker === opener,
                  eligible(opener, inBar: true), presenter?.invocation(of: opener)?.target === pop,
                  let bar = barMenu?.bar() else { return nil }
            return (Self.menuInteractions(of: bar), pop.menuTitle ?? "", false)
        case .button(let id, let gen):
            guard eligible(opener, inBar: false), presenter?.invocation(of: opener)?.target === pop else { return nil }
            let heading = pop.menuTitle ?? "", headed = !heading.isEmpty
            return openButton(matching: (id, gen))?.contextMenuInteraction.map { ([$0], heading, headed) }
        case .direct:
            if let interaction = context.keptInteraction(showing: pop, from: opener) { return ([interaction], "", false) }
            let inBar = barMenu.map { $0.popover === pop && $0.invoker === opener } ?? false
            guard eligible(opener, inBar: inBar), presenter?.invocation(of: opener)?.target === pop else { return nil }
            let heading = pop.menuTitle ?? "", headed = !heading.isEmpty && !inBar
            if inBar, let bar = barMenu?.bar() { return (Self.menuInteractions(of: bar), heading, headed) }
            return openButton(matching: nil)?.contextMenuInteraction.map { ([$0], heading, headed) }
        }
    }
    #endif

    /// What a visible menu becomes: Exact's menu takes the new children and
    /// an open submenu the one built for it; UIKit calls this for the menu
    /// and then for each open submenu. Any other menu is left as it is.
    static func updated(_ visible: UIMenu, children: [UIMenuElement], submenus: [UIMenu.Identifier: UIMenu]) -> UIMenu {
        if visible.identifier == menuIdentifier { return visible.replacingChildren(children) }
        return submenus[visible.identifier] ?? visible
    }
}

#if os(iOS)
final class NodeMenuInteraction: UIContextMenuInteraction {
    weak var kept: KeptMenu?
    private var attached = false

    override func didMove(to view: UIView?) {
        super.didMove(to: view)
        if attached { kept?.syncOwed = true }
        attached = view != nil
    }
}
#endif

extension Presenter {
    /// `showModal(id)`, `close(id)` from an action (LLP 1115 D6): a
    /// confirmation by its id, the platform's alert or sheet (MenusIOS).
    func dialogCommand(_ name: String, _ id: String) {
        noteSharedIDs(name, [id])
        if name == "showModal" { menus.showModal(id) } else { menus.closeModal(id) }
    }
}
#endif
