// Which `aria-keyshortcuts` button a key may reach, on every Apple host, by
// the rule the web host's input-glue.js keeps and the Linux host's
// `shortcuts.rs` states: a button bound to a world's action (`action="buy"`)
// is one, pressed as a click presses it, so a focused canvas never hears its
// key (LLP 1132 D11). None behind the frontmost
// shown `aria-modal` view (gallery F22: Escape left the selection mode
// behind an open dialog instead of closing it), and never Enter or Space
// while the focus is a control those keys activate (onboarding F27: Enter
// on the focused Back went to the Next button's shortcut).
#if os(macOS)
import AppKit
#else
import UIKit
#endif

extension Presenter {
    /// The frontmost shown `aria-modal` view, the most recently made of
    /// those shown: while one is up only shortcuts inside it are heard.
    var shortcutModal: NodeView? {
        #if os(iOS) || os(tvOS)
        // A dialog in its sheet is modal with nothing written (LLP 1115.000 D11.5).
        let dialog = dialogs.topDialog
        #else
        let dialog = dialogs.active
        #endif
        let ariaModal = chrome.ids("accessibilityModal").sorted().compactMap { views[$0] }
            .last { $0.props["accessibilityModal"] == "true" && $0.accessibilityVisible && (dialog == nil || shortcutWithin($0, dialog!)) }
        return ariaModal ?? dialog
    }

    /// Press `node` as its shortcut: a world's control is a down and an up
    /// of its action on the assistive contact, which moves no focus, then
    /// its authored `press`, if it has one, as the web's click runs both. A
    /// disabled button takes its key and presses nothing, as on the web.
    /// An app-wide menu item (the Mac's app menu and Help) presses it under
    /// a modal dialog too.
    func pressShortcut(_ node: NodeView, appWide: Bool = false) {
        guard !node.disabled else { return }
        #if os(macOS)
        let press = { self.press($0, outsideModal: appWide) }
        #else
        let press = { self.press($0) }
        #endif
        guard node.isSurfaceControl else { return press(node.id) }
        let contact = NodeView.assistiveContact
        if node.control("down", id: contact) { _ = node.control("up", id: contact) }
        if node.handlers.contains("press") { press(node.id) }
    }

    /// Whether `node` lies inside `ancestor` through logical parents (crossing
    /// lifted popovers on iOS/tvOS and macOS so descendant popovers inside a
    /// modal dialog stay live while non-descendant popovers outside it do not).
    func shortcutWithin(_ node: KeyPlatformView, _ ancestor: KeyPlatformView) -> Bool {
        var current: KeyPlatformView? = node
        while let view = current {
            if view === ancestor { return true }
            #if os(macOS)
            if let entry = menus.entries.first(where: { $0.popover === view }) {
                current = entry.parent
            } else {
                current = eventParent(of: view)
            }
            #else
            current = menus.logicalParent(of: view) ?? eventParent(of: view)
            #endif
        }
        return false
    }

    /// Open popover layer rank for `node` (0 for base/modal layer; higher means
    /// a more recently opened popover within the active modal boundary).
    func shortcutLayerRank(of node: NodeView) -> Int {
        let modal = shortcutModal
        #if os(macOS)
        var best = 0
        for entry in menus.entries {
            if let modal, !shortcutWithin(entry.popover, modal) { continue }
            if node.isDescendant(of: entry.popover) { best = max(best, entry.order) }
        }
        return best
        #else
        var best = 0
        for entry in menus.agentOpen.values {
            guard let popover = entry.popover else { continue }
            if let modal, !shortcutWithin(popover, modal) { continue }
            if node.isDescendant(of: popover) { best = max(best, entry.order + 1) }
        }
        return best
        #endif
    }

    /// Minimum layer rank required for a plain `Escape` shortcut to fire when
    /// an open dismissible popover (`auto` or `hint`) is active within the
    /// modal boundary (0 when none is open, or only manual popovers are open).
    func shortcutAutoEscapeFloor() -> Int {
        let modal = shortcutModal
        #if os(macOS)
        var floor = 0
        for entry in menus.entries {
            guard entry.stack != nil || menus.platformEscapes(entry) else { continue }
            if let modal, !shortcutWithin(entry.popover, modal) { continue }
            floor = max(floor, entry.order)
        }
        if let alert = alerts.presented, alert.popover, !alert.withdrawn,
           alert.stack != nil || alerts.canEscape(alert),
           let pop = alert.node, modal.map({ shortcutWithin(pop, $0) }) ?? true {
            floor = max(floor, alert.order)
        }
        return floor
        #else
        var floor = 0
        for entry in menus.agentOpen.values {
            guard let popover = entry.popover, entry.stack != nil else { continue }
            if let modal, !shortcutWithin(popover, modal) { continue }
            floor = max(floor, entry.order + 1)
        }
        if let menu = menus.barMenu, menu.stack != nil, let popover = menu.popover,
           modal.map({ shortcutWithin(popover, $0) }) ?? true {
            floor = max(floor, menu.order + 1)
        }
        return floor
        #endif
    }

    private static let arrowKeys: Set<String> = [
        "ArrowUp", "ArrowDown", "ArrowLeft", "ArrowRight", "Home", "End", "PageUp", "PageDown",
    ]
    private static let arrowRoles: Set<String> = [
        "slider", "spinbutton", "radio", "tab", "menuitem", "menuitemcheckbox", "menuitemradio", "option", "treeitem",
    ]

    /// Whether `node`'s shortcut may take `key` (the web's name) with the
    /// modifiers `held` (`KeyCodes.held`), the focus being `focus`.
    func shortcutAdmits(_ node: NodeView, key: String, held: String, focus: NodeView?) -> Bool {
        if let modal = shortcutModal, !shortcutWithin(node, modal) { return false }
        if held.isEmpty, key == "Enter" || key == " " || key == "Space", let focus, focus !== node,
           focus.isButton || focus.handlers.contains("press") { return false }
        if (held.isEmpty || held == "Shift+"), Self.arrowKeys.contains(key), let focus {
            var current: NodeView? = focus
            while let n = current {
                let controlType = n.kind == "control" ? n.props["type"] : nil
                if controlType == "range" || controlType == "radio" || controlType == "select"
                    || n.props["accessibilityRole"].map(Self.arrowRoles.contains) == true {
                    return false
                }
                current = n.nodeSuperview
            }
        }
        return true
    }
}
