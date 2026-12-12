#if os(macOS)
import AppKit

extension MenuHost {
    /// Keep a bubbled handler's invocation separate from this click's button, and
    /// pass neutral input when `touched` is inside a painted `NSMenu` substitute.
    func activating(from touched: NodeView, pressing target: NodeView?, inline: UInt32? = nil, _ press: (PressInput?) -> Void) {
        let input: PressInput? = inSubstitutedMenu(touched) ? .neutral : nil
        guard let presenter else { return press(input) }
        let source = presenter.activationButton(from: touched, inline: inline)
        guard source !== target else { return press(input) }
        let token = source?.pressMoves, previous = invocationOwner
        invocationOwner = target
        press(input)
        invocationOwner = previous
        guard let source, source.pressMoves == token, presenter.views[source.id] === source else { return }
        let bubbled = source.inert && !source.authoredInert
        presenter.dialogs.command(source, bubbled: bubbled)?()
        command(source, bubbled: bubbled)?()
    }

    // MARK: A window toolbar's or status item's menu (LLP 1115.002 D2, LLP 1133.025 D4)

    /// The toolbar's menu AppKit tracks (`itemMenu`), painted in place under a hint (`paintNative`), in the stack
    /// and at the rank it opened in. A status item's stays AppKit's. Either closes instead once no longer valid
    /// (`itemMenuValid`). True when it changed.
    func paintItemMenu(_ menu: InvokerMenu) -> Bool {
        guard let presenter, let pop = menu.shows else { return false }
        guard itemMenuValid(menu), let kind = menu.kind, let source = menu.source else {
            close(pop, restoreFocus: false)
            return true
        }
        guard !presenter.statusItems.places(source), let window = paintWindow(pop, from: source) else { return false }
        assert(!entries.contains { $0.popover === pop }, "a popover an item menu shows is in no entry")
        itemMenu = nil
        menu.shows = nil
        let visible = sourceVisible(source)
        let entry = Entry(pop, kind: kind, stack: menu.stack, source: visible ? source : nil, invoker: source,
                          previous: focusOwner(window), run: nil, spared: !visible && menu.spared)
        entry.order = menu.order
        entry.keepsPainted = true
        if entry.kind == .manual { entry.paintedMenu = true }
        insertByOrder(entry)
        paint(entry, in: window)
        entry.layer.isHidden = rendersNothing(pop, in: entry.stack)
        menu.cancelTrackingWithoutAnimation()
        layout()
        refresh()
        return true
    }

    /// Whether the toolbar's or status item's menu still shows what its `fill` settled: its popover live, in the
    /// page, in that state, a menu's shape, not inert and shown; its button valid through `invokerHolds`.
    func itemMenuValid(_ menu: InvokerMenu) -> Bool {
        guard let pop = menu.shows, let source = menu.source else { return false }
        return live(pop) && connected(pop) && pop.popoverKind == menu.kind && isMenuShaped(pop) && !pop.inert
            && pop.style["display"]?.string != "none" && invokerHolds(source, spared: &menu.spared, stack: .auto)
    }

    /// The popover a toolbar's menu item shows for `source`: the one it
    /// shows or toggles (`Invocation`), when it is a button menu's shape (D3)
    /// and no confirmation.
    func toolbarPopover(of source: NodeView) -> NodeView? {
        guard let invocation = popoverInvocation(source), invocation.opens,
              !isConfirmation(invocation.target), isMenuShaped(invocation.target) else { return nil }
        return invocation.target
    }

    /// The menu of a toolbar's menu item for `source`. AppKit pops it up
    /// from its own item, so nothing here tracks it: it is empty until it
    /// opens, and filled then from the popover's rows as they are
    /// (`menuNeedsUpdate`).
    func toolbarMenu(for source: NodeView) -> NSMenu {
        let menu = InvokerMenu()
        menu.source = source
        menu.autoenablesItems = false
        menu.delegate = self
        NotificationCenter.default.addObserver(self, selector: #selector(trackingBegan), name: NSMenu.didBeginTrackingNotification, object: menu)
        NotificationCenter.default.addObserver(self, selector: #selector(trackingEnded), name: NSMenu.didEndTrackingNotification, object: menu)
        return menu
    }

    /// The popover's `toggle` follows AppKit's tracking of the menu, not its
    /// filling or `menuWillOpen`/`menuDidClose`, which an accessibility
    /// client's read of a closed menu also sends. It opens once AppKit
    /// tracks it and `fill` has filled it, in either order: a status item's
    /// tracking begins before its rows are asked for.
    @objc private func trackingBegan(_ note: Notification) {
        guard let menu = note.object as? InvokerMenu else { return }
        menu.tracking = true
        if menu.declined {
            let forward = menu.forwardClick
            (menu.declined, menu.forwardClick) = (false, false)
            menu.cancelTrackingWithoutAnimation()
            if forward { forwardDeclinedClick(for: menu.source) }
            return
        }
        if menu.shows != nil { opened(menu) }
    }

    @objc private func trackingEnded(_ note: Notification) {
        guard let menu = note.object as? InvokerMenu else { return }
        menu.tracking = false
        itemMenuClosed(menu)
        menu.shows = nil
    }

    /// Closes `menu` and its stack dependents if it is open, with its popover's `toggle`.
    /// Ending AppKit's tracking is the caller's.
    func itemMenuClosed(_ menu: InvokerMenu) {
        guard itemMenu === menu, let pop = menu.shows else { return }
        closeDependents(of: pop, restoreFocus: false)
        guard itemMenu === menu, menu.shows === pop else { return }
        itemMenu = nil
        menu.shows = nil
        presenter?.popoverEvents.changed(pop, open: false)
    }

    /// Opens `menu`, filled and tracked, at a new rank in the stack its `fill` settled, if what it shows is still
    /// as that fill found it and open nowhere else.
    private func opened(_ menu: InvokerMenu) {
        guard let presenter, let pop = menu.shows else { return }
        assert(itemMenu == nil && menu.tracking, "AppKit tracks one menu at a time")
        guard !showsAsPopover(pop), itemMenuValid(menu) else {
            menu.shows = nil
            menu.cancelTrackingWithoutAnimation()
            return
        }
        menu.order = presenter.dialogs.nextTopLayerOrder()
        itemMenu = menu
        presenter.popoverEvents.changed(pop, open: true)
    }

    /// Refuses tracking `menu`, and runs the button's command only once tracking or driver activation confirms
    /// a click (never on an accessibility client's `menuNeedsUpdate` read).
    private func decline(_ menu: InvokerMenu, forwardClick: Bool = false, activated: Bool = false) {
        if menu.tracking {
            menu.cancelTrackingWithoutAnimation()
            if forwardClick { forwardDeclinedClick(for: menu.source) }
        } else if activated {
            if forwardClick { forwardDeclinedClick(for: menu.source) }
        } else {
            menu.declined = true
            menu.forwardClick = forwardClick
        }
    }

    private func forwardDeclinedClick(for source: NodeView?) {
        guard let presenter, let source else { return }
        // A list may renew the source for another item before this turn: its item was not clicked.
        let incarnation = source.incarnation
        DispatchQueue.main.async { [weak self, weak presenter, weak source] in
            guard let self, let presenter, let source, source.incarnation == incarnation else { return }
            presenter.dialogs.command(source, fromNativeMenu: true)?()
            self.command(source, fromNativeMenu: true)?()
        }
    }

    /// A toolbar or status item's menu, filled as it opens: the button's own `press`
    /// first, as a click on it in the page runs before its menu shows (it
    /// may make the rows), then the popover's rows now. A chosen row presses
    /// on the next turn, once, as a button menu's does (`pick`).
    func fill(_ menu: InvokerMenu, activated: Bool = false) {
        menu.fillToken &+= 1
        let token = menu.fillToken
        menu.removeAllItems()
        // Tracking may have opened it with an earlier fill's popover (an accessibility client's read of a closed
        // menu fills it). That closes, and this fill opens it again.
        itemMenuClosed(menu)
        (menu.shows, menu.declined, menu.forwardClick) = (nil, false, false)
        // A fill AppKit does not track yet holds for this turn alone: a toolbar's tracking begins in its fill's turn,
        // and what an accessibility client's read or the agent's tap filled opens nothing later.
        if !menu.tracking {
            DispatchQueue.main.async { [weak menu] in
                if let menu, !menu.tracking, menu.fillToken == token {
                    (menu.shows, menu.declined, menu.forwardClick) = (nil, false, false)
                }
            }
        }
        guard let presenter, let source = menu.source, live(source), connected(source), !source.inert, !source.disabled,
              sourceVisible(source), presenter.toolbar.contains(source) || presenter.statusItems.places(source) else {
            return decline(menu, activated: activated)
        }
        if source.handlers.contains("press") {
            presenter.commitPendingEdit()
            presenter.onPress?(source.id)
        }
        guard live(source), connected(source), !source.inert, !source.disabled, sourceVisible(source) else {
            return decline(menu, activated: activated)
        }
        guard let pop = toolbarPopover(of: source), !showsAsPopover(pop) else {
            // Its handler made it invoke something other than a menu, or what it shows is open already (painted in
            // its menu's place, say): no menu opens, and once tracking or driver activation confirms the click it
            // runs as a press would.
            return decline(menu, forwardClick: true, activated: activated)
        }
        guard connected(pop), !pop.inert, pop.style["display"]?.string != "none", let kind = pop.popoverKind else {
            return decline(menu, activated: activated)
        }
        assert(pop.platformMayDismiss, "a hint, or a word outside the four, is never a toolbar or status-item menu")
        guard let prepared = prepareShow(pop, kind: kind, source: source),
              live(pop), live(source), connected(pop), connected(source),
              pop.popoverKind == kind, isMenuShaped(pop), !showsAsPopover(pop),
              !pop.inert, pop.style["display"]?.string != "none",
              prepared.spared || sourceVisible(source) else { return decline(menu, activated: activated) }
        recordPresentation(of: pop)
        let built = self.menu(of: pop, from: source, spared: prepared.spared)
        for item in built.items {
            built.removeItem(item)
            menu.addItem(item)
        }
        (menu.shows, menu.kind, menu.stack, menu.spared) = (pop, kind, prepared.stack, prepared.spared)
        if presenter.statusItems.places(source) { presenter.statusItems.endMenu(menu) }
        if menu.tracking { opened(menu) }
    }
}

/// The menu of a window toolbar's or status item's menu button: the authored button whose
/// popover it shows (LLP 1115.002 D2, LLP 1133.025 D4).
final class InvokerMenu: NSMenu {
    weak var source: NodeView?
    /// The popover it shows: as it was filled, until its tracking ends.
    weak var shows: NodeView?
    /// `shows`'s state and stack, as its show settled them, and whether that show hid `source` (`MenuHost.prepareShow`).
    var kind: PopoverKind?
    var stack: PopoverStack?
    var spared = false
    /// Its fill opens nothing: its tracking ends as it begins (`MenuHost.fill`).
    var declined = false
    /// Whether a declined fill should forward the click as a button command once tracking begins.
    var forwardClick = false
    /// Identifies the latest `fill`, so a previous turn's cleanup never clears a newer fill.
    var fillToken: UInt64 = 0
    /// Its rank in the top layer once open (`MenuHost.opened`).
    var order = 0
    /// Whether AppKit is tracking it.
    var tracking = false
}

extension MenuHost: NSMenuDelegate {
    package func menuNeedsUpdate(_ menu: NSMenu) {
        if let menu = menu as? InvokerMenu { fill(menu) }
    }
    /// A key's search for its menu item fills no toolbar menu: a row's
    /// shortcut is the page's (ShortcutsMac.swift), and filling presses the
    /// button.
    package func menuHasKeyEquivalent(_ menu: NSMenu, for event: NSEvent, target: AutoreleasingUnsafeMutablePointer<AnyObject?>, action: UnsafeMutablePointer<Selector?>) -> Bool { false }
}
#endif
