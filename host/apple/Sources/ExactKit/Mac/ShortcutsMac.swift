// App-declared aria-keyshortcuts: one button action for keys, menus, and clicks.
#if os(macOS)
import AppKit

private struct Shortcut {
    let key: String
    let modifiers: NSEvent.ModifierFlags
    /// AppKit represents named keys in menu equivalents by control/function
    /// characters, not the web's names (which remain the declaration syntax).
    private static let namedKeys: [String: String] = [
        "Enter": "\r", "Tab": "\t", "Escape": "\u{1b}", "Space": " ",
        "Backspace": "\u{8}", "Delete": "\u{f728}", "Insert": "\u{f727}",
        "ArrowUp": "\u{f700}", "ArrowDown": "\u{f701}",
        "ArrowLeft": "\u{f702}", "ArrowRight": "\u{f703}",
        "Home": "\u{f729}", "End": "\u{f72b}",
        "PageUp": "\u{f72c}", "PageDown": "\u{f72d}", "Plus": "+",
    ]
    var keyEquivalent: String {
        if let value = Self.namedKeys[key] { return value }
        if key.hasPrefix("F"), let n = Int(key.dropFirst()), (1...35).contains(n) {
            return String(UnicodeScalar(0xf704 + n - 1)!)
        }
        return key
    }
    init?(_ text: Substring) {
        var parts = text.split(separator: "+", omittingEmptySubsequences: false)
        let last: Substring
        // ARIA spells this key "Plus". Accept a literal '+' too, including
        // the trailing separator in a chord such as Meta++.
        if text == "+" { last = "Plus"; parts.removeAll() }
        else if parts.count >= 3, parts.suffix(2).allSatisfy(\.isEmpty) {
            last = "Plus"; parts.removeLast(2)
        } else if let part = parts.popLast() { last = part }
        else { return nil }
        let function = Int(last.dropFirst()).map { (1...35).contains($0) && last == "F\($0)" } == true
        guard last.count == 1 || Self.namedKeys[String(last)] != nil || function else { return nil }
        if parts.contains("Mod"), parts.contains("Control") || parts.contains("Meta") { return nil }
        var mask: NSEvent.ModifierFlags = []
        for part in parts {
            switch part {
            case "Mod", "Meta": mask.insert(.command)
            case "Control": mask.insert(.control)
            case "Alt": mask.insert(.option)
            case "Shift": mask.insert(.shift)
            default: return nil
            }
        }
        key = last.count == 1 ? last.lowercased() : String(last)
        modifiers = mask
    }
    func matches(_ event: NSEvent) -> Bool {
        guard event.modifierFlags.intersection([.command, .control, .option, .shift]) == modifiers else { return false }
        if ["Enter", "Tab", "Escape", "Backspace", "Delete", "ArrowUp", "ArrowDown", "ArrowLeft", "ArrowRight"].contains(key) {
            return NodeView.keyName(event) == key
        }
        if modifiers.contains(.shift), key.count == 1, let digit = key.first, digit >= "0", digit <= "9",
           KeyCodes.code(event) == "Digit\(digit)" {
            return true
        }
        var characters = event.charactersIgnoringModifiers
        // Command can select another layout and omit Shift from characters.
        // Ask that layout for Shift's glyph first. US omits Shift there too,
        // so use charactersIgnoringModifiers only when Command kept the base key.
        if modifiers.contains(.command), !modifiers.contains(.control) {
            characters = event.characters
            if modifiers.contains(.shift), let command = event.characters(byApplyingModifiers: .command),
               characters?.lowercased() == command.lowercased() {
                if let shifted = event.characters(byApplyingModifiers: [.command, .shift]), shifted.lowercased() != command.lowercased() {
                    characters = shifted
                } else if command.lowercased() == event.characters(byApplyingModifiers: [])?.lowercased() {
                    characters = event.charactersIgnoringModifiers
                }
            }
        }
        // Option changes the logical key (Option-C produces ç, Option-E is a
        // dead key ""). Match the produced character first (so Alt+ç still
        // works), then fall back to the layout's un-Option'd key via public
        // AppKit API so Alt+C / Alt+E / Meta+Alt+K match outside text fields.
        if modifiers.contains(.option) {
            characters = event.characters
            if modifiers.contains(.control), characters?.unicodeScalars.contains(where: { $0.value < 0x20 }) == true {
                characters = event.characters(byApplyingModifiers: event.modifierFlags.intersection([.shift, .capsLock, .option]))
            }
            if characters?.lowercased() == keyEquivalent.lowercased() { return true }
            let optionProducedDeadOrNonAscii = characters == nil || characters!.isEmpty
                || characters!.unicodeScalars.contains(where: { $0.value > 0x7f })
            if optionProducedDeadOrNonAscii {
                let unoptioned = event.characters(byApplyingModifiers: event.modifierFlags.intersection([.command, .shift, .capsLock]))
                    ?? event.charactersIgnoringModifiers
                if unoptioned?.lowercased() == keyEquivalent.lowercased() { return true }
                if let unoptioned, Self.typesNonLatin(unoptioned),
                   let physical = KeyCodes.asciiCharacters(event.keyCode, shift: event.modifierFlags.contains(.shift), option: false),
                   physical.lowercased() == keyEquivalent.lowercased() {
                    return true
                }
            }
        }
        if characters?.lowercased() == keyEquivalent.lowercased() { return true }
        // A key that types no Latin character (ㅠ on B under Korean 2-Set,
        // Russian, Greek) is the one the ASCII-capable layout puts there, as
        // the web falls back to `code`. A Latin layout's own character
        // (AZERTY, Dvorak, German's ö) stays the key, so no chord fires twice.
        guard let typed = characters, Self.typesNonLatin(typed),
              let physical = KeyCodes.asciiCharacters(event.keyCode, shift: event.modifierFlags.contains(.shift),
                                                       option: modifiers.contains(.option)) else { return false }
        return physical.lowercased() == keyEquivalent.lowercased()
    }
    /// Characters outside ASCII, the Latin script and AppKit's function-key range.
    static func typesNonLatin(_ characters: String) -> Bool {
        characters.unicodeScalars.contains { $0.value > 0x7f && !(0xf700...0xf8ff).contains($0.value) }
            && characters.range(of: "\\p{Latin}", options: .regularExpression) == nil
    }
    /// The chords a Mac's Edit menu holds (Apple's HIG): Undo, Redo, Cut,
    /// Copy, Paste and its variants, Select All, Duplicate, and Find with
    /// its next and previous (studio diary R16).
    var isEdit: Bool {
        if isPasteVariant { return true }
        switch (key, modifiers) {
        case ("z", .command), ("z", [.command, .shift]), ("x", .command), ("c", .command), ("v", .command),
             ("a", .command), ("d", .command), ("f", .command), ("g", .command), ("g", [.command, .shift]): return true
        default: return false
        }
    }
    /// A paste variant, which the HIG puts right after Paste: Paste and
    /// Match Style ⌥⇧⌘V (TextEdit, Safari, Chrome) and ⇧⌘V, Chrome's other
    /// chord for it and many apps' Paste as Text.
    var isPasteVariant: Bool {
        key == "v" && (modifiers == [.command, .shift] || modifiers == [.command, .shift, .option])
    }
    /// The chords a Mac's View menu holds: zoom in, out and to actual size,
    /// and the Control-Command ones (Show Sidebar ⌃⌘S, Full Screen ⌃⌘F).
    var isView: Bool {
        if modifiers == [.command, .control] { return true }
        return modifiers.subtracting(.shift) == .command && ["=", "Plus", "+", "-", "0"].contains(key)
    }
    func permits(_ responder: NSResponder?) -> Bool {
        // A declared command can use Command/Control inside an editor. Text,
        // cursor motion and Option's text input stay with its input client;
        // Escape retains the existing application's cancel shortcut.
        key == "Escape" || !modifiers.intersection([.command, .control]).isEmpty
            || (responder as? NSView)?.inputContext == nil
    }
}

/// AppKit accepts extra Shift for some equivalents, including Return and arrows.
/// Filter only while looking up a shortcut: labels and ordinary menu selection
/// (including Return on the highlighted item) retain AppKit's usual behavior.
final class ShortcutMenu: NSMenu {
    // LLP 1021 §5.3: AppKit can insert these after the app installs its bar.
    // Keep its objects for restoration, suppressing presentation and equivalents.
    private var removalIDs = Set<String>()
    fileprivate func removeStandardItems(_ ids: Set<String>) {
        removalIDs = ids
        watchTracking()
        applyRemovals(late: tracking)
    }
    /// What each removed item was: hidden (a hidden alternate's chord), and
    /// whether its chord worked hidden.
    private var removed: [(NSMenuItem, Bool, Bool)] = []
    /// Items no removal holds any more, with what a write put off has yet
    /// to give back.
    private var unrestored: [(NSMenuItem, Bool, Bool)] = []
    override func update() {
        super.update()
        applyRemovals(late: false)
    }
    override func insertItem(_ newItem: NSMenuItem, at index: Int) {
        super.insertItem(newItem, at: index)
        applyRemovals(late: false)
    }
    /// Records `hidden` as what `item` goes back to when its removal ends,
    /// if a removal here holds it or its restoration is still to be
    /// written. The host's sync sets its own items' state through this, so
    /// it never writes a state the removal then reverses.
    /// Whether a removal here holds `item`: its chord is out of the lookup.
    fileprivate func silences(_ item: NSMenuItem) -> Bool { removed.contains { $0.0 === item } }
    fileprivate func holdHidden(_ item: NSMenuItem, _ hidden: Bool) -> Bool {
        var held = false
        for index in removed.indices where removed[index].0 === item { removed[index].1 = hidden; held = true }
        for index in unrestored.indices where unrestored[index].0 === item { unrestored[index].1 = hidden; held = true }
        return held
    }
    // An open menu is a table AppKit lays out, and a plan batch can arrive
    // inside that layout: a menu item's own view entering the menu's window
    // can make it key (Help's search field), which posts the window facts.
    // An item shown or hidden there inserts or deletes a row, and AppKit
    // throws (`-[NSTableRowData insertRowsAtIndexes:withRowAnimation:]`).
    // So a removal writes only what changes, and a batch's change while the
    // menu is open is written on the next turn of the run loop, outside any
    // layout.
    private var tracking = false, writeScheduled = false
    private var trackingObservers: [NSObjectProtocol] = []
    private func watchTracking() {
        guard trackingObservers.isEmpty else { return }
        // The object is the menu bar for its menus, or a popped-up menu.
        let center = NotificationCenter.default
        trackingObservers = [(NSMenu.didBeginTrackingNotification, true), (NSMenu.didEndTrackingNotification, false)].map { name, begins in
            center.addObserver(forName: name, object: nil, queue: nil) { [weak self] note in
                guard let self, let root = note.object as? NSMenu,
                      sequence(first: self as NSMenu, next: \.supermenu).contains(where: { $0 === root }) else { return }
                self.tracking = begins
            }
        }
    }
    deinit { trackingObservers.forEach(NotificationCenter.default.removeObserver) }
    /// `late`: write on the run loop's next turn.
    private func applyRemovals(late: Bool) {
        guard !removalIDs.isEmpty || !removed.isEmpty || !unrestored.isEmpty else { return }
        let previous = unrestored + removed
        // Each item as it was before any removal: as saved for one removed
        // or still to be restored, as it is for any other.
        var saved: [ObjectIdentifier: (Bool, Bool)] = [:]
        for (item, hidden, hiddenEquivalent) in previous where saved[ObjectIdentifier(item)] == nil {
            saved[ObjectIdentifier(item)] = (hidden, hiddenEquivalent)
        }
        let restored = { (item: NSMenuItem) in saved[ObjectIdentifier(item)] ?? (item.isHidden, item.allowsKeyEquivalentWhenHidden) }
        var next: [(NSMenuItem, Bool, Bool)] = []
        // A hidden submenu's items keep their chords (AppKit), so a removed
        // submenu's go with it; the app's own commands stay.
        func remove(_ item: NSMenuItem) {
            let (hidden, hiddenEquivalent) = restored(item)
            next.append((item, hidden, hiddenEquivalent))
            for child in item.submenu?.items ?? [] where !(child.target is ShortcutHost) { remove(child) }
        }
        // An item hidden on its own is left out, unless a removal already
        // holds it: the host may hide one of its own items under a removal.
        for item in items where !(item.target is ShortcutHost) {
            let (hidden, hiddenEquivalent) = restored(item)
            guard !hidden || hiddenEquivalent || removed.contains(where: { $0.0 === item }),
                  let id = Self.standardID(item), removalIDs.contains(id) else { continue }
            remove(item)
        }
        let kept = Set(next.map { ObjectIdentifier($0.0) })
        let restores = previous.filter { item, hidden, hiddenEquivalent in
            !kept.contains(ObjectIdentifier(item)) && (item.isHidden != hidden || item.allowsKeyEquivalentWhenHidden != hiddenEquivalent)
        }
        // Removed from now, though written later: `performKeyEquivalent`
        // leaves its chord out at once.
        removed = next
        let hides = next.map(\.0).filter { !$0.isHidden || $0.allowsKeyEquivalentWhenHidden }
        if late && (!restores.isEmpty || !hides.isEmpty) {
            unrestored = restores
            guard !writeScheduled else { return }
            writeScheduled = true
            RunLoop.main.perform(inModes: [.common]) { [weak self] in
                self?.writeScheduled = false
                self?.applyRemovals(late: false)
            }
            return
        }
        unrestored = []
        for (item, hidden, hiddenEquivalent) in restores.reversed() {
            if item.isHidden != hidden { item.isHidden = hidden }
            if item.allowsKeyEquivalentWhenHidden != hiddenEquivalent { item.allowsKeyEquivalentWhenHidden = hiddenEquivalent }
        }
        for item in hides {
            if item.allowsKeyEquivalentWhenHidden { item.allowsKeyEquivalentWhenHidden = false }
            if !item.isHidden { item.isHidden = true }
        }
        placeSpeech()
    }
    /// AppKit puts Writing Tools and its separator after Edit's Find and
    /// before Spelling and Grammar, hidden or not, and once only; in an Edit
    /// menu without them, after Speech (measured, macOS 26.6). So while all
    /// of Find to Transformations are removed, Speech leads them, and the
    /// menu reads Speech, Writing Tools, AutoFill as one without them does,
    /// with no separator twice.
    private func placeSpeech() {
        let group = items.filter { item in Self.standardID(item).map(Self.speechGroup.contains) == true }
        guard let speech = items.first(where: { $0.identifier == DevMenu.speechIdentifier }),
              let first = group.first, let last = group.last else { return }
        let leads = group.allSatisfy { item in removed.contains { $0.0 === item } }
        let at = index(of: speech)
        if leads ? at + 1 == index(of: first) : at == index(of: last) + 1 { return }
        removeItem(speech)
        insertItem(speech, at: leads ? index(of: first) : index(of: last) + 1)
    }
    private static let speechGroup: Set<String> = ["find", "spelling-and-grammar", "substitutions", "transformations"]
    static func standardID(_ item: NSMenuItem) -> String? {
        // The host's own submenus, by the identifiers it gives them (`DevMenu.removable`).
        if let id = item.identifier, let name = DevMenu.removable.first(where: { $0.value == id })?.key { return name }
        // Paste and Match Style is the ⌥⇧⌘V `pasteAsPlainText:`; Edit's ⇧⌘V
        // one, when an app command stands in for it, is the app's.
        if item.action == #selector(NSTextView.pasteAsPlainText(_:)) { return "paste-and-match-style" }
        switch item.action.map(NSStringFromSelector) {
        case "performClose:": return "close-window"
        case "back:": return "back"
        case "forward:": return "forward"
        case "showHelp:": return "app-help"
        case "actualSize:": return "actual-size"
        case "zoomIn:": return "zoom-in"
        case "zoomOut:": return "zoom-out"
        case "closeAll:": return "close-all"
        case "toggleTabBar:": return "show-tab-bar"
        case "toggleTabOverview:": return "show-all-tabs"
        case "toggleFullScreen:": return "enter-full-screen"
        case "performMiniaturize:": return "minimize"
        case "performZoom:": return "zoom"
        case "arrangeInFront:": return "bring-all-to-front"
        case "selectPreviousTab:": return "show-previous-tab"
        case "selectNextTab:": return "show-next-tab"
        case "moveTabToNewWindow:": return "move-tab-to-new-window"
        case "mergeAllWindows:": return "merge-all-windows"
        default: return nil
        }
    }

    /// The key a lookup here is for, which an item's action reads: AppKit's
    /// `currentEvent` is not the agent's key, nor any key a caller hands the bar.
    fileprivate static var lookingUp: NSEvent?
    override func performKeyEquivalent(with event: NSEvent) -> Bool {
        let outer = Self.lookingUp
        Self.lookingUp = event
        defer { Self.lookingUp = outer }
        // A removed item's chord, and its submenu's, is out of the lookup:
        // AppKit sends a hidden item's chord whatever its
        // `allowsKeyEquivalentWhenHidden` (measured, macOS 26.6).
        let silenced = removed.compactMap { item, _, _ in item.keyEquivalent.isEmpty ? nil : (item, item.keyEquivalent) }
        for (item, _) in silenced { item.keyEquivalent = "" }
        defer { for (item, key) in silenced where item.keyEquivalent.isEmpty { item.keyEquivalent = key } }
        if historyArrow(event) { return true }
        // AppKit compares the typed character with the item's, so a key that
        // types no Latin one (ㅠ under Korean 2-Set) misses ⌘B: the item its
        // physical key's chord names runs here instead (its action validates,
        // and AppKit too takes a matching key for a disabled item).
        if let typed = event.charactersIgnoringModifiers, Shortcut.typesNonLatin(typed),
           let index = items.firstIndex(where: { item in
               (item.target as? ShortcutHost)?.menuEquivalent(item, matching: event).isEmpty == false
           }) {
            performActionForItem(at: index)
            return true
        }
        // AppKit caches equivalents internally, so its stored value must be
        // cleared for the lookup. Restore from current declarations: a command
        // may synchronously update the plan and its menu while being dispatched.
        let suppressed: [(NSMenuItem, ShortcutHost)] = items.compactMap { item in
            guard let host = item.target as? ShortcutHost, !item.keyEquivalent.isEmpty,
                  host.menuEquivalent(item, matching: event).isEmpty else { return nil }
            item.keyEquivalent = ""
            return (item, host)
        }
        defer { for (item, host) in suppressed { item.keyEquivalent = host.menuEquivalent(item) } }
        return super.performKeyEquivalent(with: event)
    }

    /// Command-Left and Command-Right act as Go ▸ Back and Go ▸ Forward outside
    /// editable text views and fields, matching Safari and Finder (expo/exact#847).
    private func historyArrow(_ event: NSEvent) -> Bool {
        guard event.type == .keyDown,
              event.keyCode == 123 || event.keyCode == 124,
              event.modifierFlags.intersection([.command, .shift, .option, .control]) == .command
        else { return false }
        let window = NSApp.keyWindow ?? NSApp.windows.first { $0.windowNumber == event.windowNumber }
        if let responder = window?.firstResponder {
            if let textView = responder as? NSTextView, textView.isEditable { return false }
            if let textField = responder as? NSTextField, textField.isEditable { return false }
        }
        let action = event.keyCode == 123 ? #selector(GoMenuTarget.back(_:)) : #selector(GoMenuTarget.forward(_:))
        guard let item = items.first(where: { $0.action == action && $0.target is GoMenuTarget }),
              !item.isHidden,
              !item.keyEquivalent.isEmpty,
              let target = item.target as? GoMenuTarget,
              target.validateMenuItem(item)
        else { return false }
        return NSApp.sendAction(action, to: target, from: item)
    }
}

package final class ShortcutHost: NSObject, NSMenuItemValidation {
    private weak var presenter: Presenter?
    private weak var fileMenu: NSMenu?
    private weak var applicationMenu: NSMenu?
    private weak var navigationMenu: NSMenu?
    private weak var editMenu: NSMenu?
    private weak var viewMenu: NSMenu?
    private weak var windowMenu: NSMenu?
    private weak var helpMenu: NSMenu?
    private var items: [UInt32: NSMenuItem] = [:]
    /// The symbol each item's image was made from: a sync runs after every batch, and a new image for
    /// the same symbol was made and set on every one.
    private var itemSymbols: [UInt32: String?] = [:]
    private let fileSeparator = NSMenuItem.separator()
    private let settingsSeparator = NSMenuItem.separator()
    private let editSeparator = NSMenuItem.separator()
    private let viewSeparator = NSMenuItem.separator()
    /// The host's own items an app command stands in for (Edit ▸ Undo, …),
    /// hidden while it does; and those whose chord an app command took, with
    /// the chord to give back (studio diary R16).
    private var replaced: [NSMenuItem] = []
    private var unbound: [(NSMenuItem, String, NSEvent.ModifierFlags)] = []
    /// The host's items the root gives another chord or none
    /// (`-exact-menu-keys`, LLP 1021 §5.3.3), with the chord each was built with.
    private var rekeyed: [(NSMenuItem, String, NSEvent.ModifierFlags)] = []
    /// The commands in the app menu or Help: the app's, not the window's
    /// (`enabled`).
    private var appWide: Set<UInt32> = []
    /// The command that is Settings… (LLP 1030.004 D5).
    private var settingsItem: UInt32?
    /// The items that show no chord: their command takes no key now and a
    /// host item has the chord (`sync`).
    private var yielding: Set<ObjectIdentifier> = []
    private var sheetObservers: [NSObjectProtocol] = []
    init(presenter: Presenter) {
        self.presenter = presenter
        super.init()
        // A sheet beginning or ending on one of the session's windows changes
        // which commands can take their key (`usable`), and not every sheet's
        // owner syncs (an open panel's does not). The sheet is attached, or
        // gone, once the call that posts this returns.
        sheetObservers = [NSWindow.willBeginSheetNotification, NSWindow.didEndSheetNotification].map { name in
            NotificationCenter.default.addObserver(forName: name, object: nil, queue: nil) { [weak self] note in
                guard self?.presenter?.hosts(note.object as? NSWindow) == true else { return }
                RunLoop.main.perform(inModes: [.common]) { self?.sync() }
            }
        }
    }
    deinit { sheetObservers.forEach(NotificationCenter.default.removeObserver) }
    /// The document is replaced: remove its menu items and restore host chords and standard items.
    func reset() {
        for item in Array(items.values) + [fileSeparator, settingsSeparator, editSeparator, viewSeparator] { item.menu?.removeItem(item) }
        items.removeAll()
        itemSymbols.removeAll()
        appWide.removeAll()
        settingsItem = nil
        yielding.removeAll()
        rekey([])
        release(keeping: [])
        for item in replaced { item.isHidden = item.identifier == DevMenu.zoomAlternate }
        replaced.removeAll()
        for menu in [fileMenu, applicationMenu, navigationMenu, editMenu, viewMenu, windowMenu, helpMenu] {
            (menu as? ShortcutMenu)?.removeStandardItems([])
        }
    }
    func attach(_ file: ShortcutMenu, application: ShortcutMenu? = nil, navigation: ShortcutMenu? = nil,
                edit: ShortcutMenu? = nil, view: ShortcutMenu? = nil, window: ShortcutMenu? = nil, help: ShortcutMenu? = nil) {
        for item in Array(items.values) + [fileSeparator, settingsSeparator, editSeparator, viewSeparator] { item.menu?.removeItem(item) }
        replaced = []
        unbound = []
        rekeyed = []
        fileMenu = file
        applicationMenu = application
        navigationMenu = navigation
        editMenu = edit
        viewMenu = view
        windowMenu = window
        helpMenu = help
        sync()
    }

    /// Each declaration's chords, by its text: a key asks for every command's,
    /// in the window and for each menu item in each of AppKit's key-equivalent
    /// passes, and so does each sync.
    private var parsed: [String: [Shortcut]] = [:]
    #if DEBUG
    /// The declarations parsed and the commands listed (`nodes()`), for tests that count the work.
    var testParses = 0, testListings = 0
    #endif
    private func declarations(_ view: NodeView) -> [Shortcut] {
        let text = view.props["accessibilityKeyShortcuts"] ?? ""
        if let chords = parsed[text] { return chords }
        #if DEBUG
        testParses += 1
        #endif
        let chords = text.split(whereSeparator: \.isWhitespace).compactMap(Shortcut.init)
        // A document that writes many distinct declarations keeps no more than these.
        if parsed.count >= 256 { parsed.removeAll() }
        parsed[text] = chords
        return chords
    }
    /// The menu id `-exact-menu` names, `dock` beside it being the Dock menu's.
    private func placement(_ view: NodeView) -> String? {
        (view.props["menuPlacement"] ?? "").split(whereSeparator: \.isWhitespace).map(String.init).first { $0 != "dock" }
    }
    /// The chord a button's item shows and takes: its first holding ⌘, else,
    /// on an item its author placed in a menu, its first holding ⌃ (LLP 1021
    /// §5.3). A chord of ⌥ or ⇧ alone types, so it stays the window's. A
    /// platform alternative does not create a second menu item.
    private func menuShortcut(_ view: NodeView) -> Shortcut? {
        let chords = declarations(view)
        if let command = chords.first(where: { $0.modifiers.contains(.command) }) { return command }
        guard let placement = placement(view), placement != "none", placement != "status" else { return nil }
        return chords.first { $0.modifiers.contains(.control) }
    }
    /// The commands `wanted` accepts, in document order, as the menus list
    /// them. `wanted` is asked before the rest, so a cheap test spares the
    /// others most of it, and only those it accepts are ordered.
    private func nodes(where wanted: (NodeView) -> Bool = { _ in true }) -> [NodeView] {
        guard let presenter else { return [] }
        #if DEBUG
        testListings += 1
        #endif
        let ids = presenter.chrome.ids("accessibilityKeyShortcuts").union(presenter.chrome.ids("menuPlacement")).union(presenter.toolbar.commands)
        let commands = Array(ids.filter { id in presenter.views[id].map { wanted($0) && isCommand($0, presenter) } ?? false })
        return presenter.chrome.inTreeOrder(commands).compactMap { presenter.views[$0] }
    }
    /// Whether `view` is a command: a shown button that declares a chord or
    /// menu, or one of the window toolbar's own.
    private func isCommand(_ view: NodeView, _ presenter: Presenter) -> Bool {
        let id = view.id
        guard presenter.chrome.ids("accessibilityKeyShortcuts").contains(id) || presenter.chrome.ids("menuPlacement").contains(id)
            || presenter.toolbar.hasCommand(id) else { return false }
        // A tab a segment shows is shown, though its view is hidden (astra's code review).
        return view.isButton && (view.pressable || view.isSurfaceControl) && (presenter.segments.shown(view) ?? presenter.sidebar.shows(view) ?? presenter.toolbar.visible(view))
            && (view.props["accessibilityKeyShortcuts"] != nil || view.props["menuPlacement"] != nil || presenter.toolbar.contains(view))
    }
    func perform(_ event: NSEvent) -> Bool {
        guard let presenter, presenter.session?.acceptsRouting != false else { return false }
        // Escape belongs to the input method while composition is active.
        if event.keyCode == 53, let editor = event.window?.firstResponder as? NSTextView, editor.hasMarkedText() { return false }
        guard event.type == .keyDown,
              (event.window?.firstResponder as? NSTextInputClient)?.hasMarkedText() != true else { return false }
        let focus = presenter.keyTarget(event.window?.firstResponder)
        let held = KeyCodes.held(event.modifierFlags)
        let keyName = NodeView.keyName(event)
        let plainEscape = event.keyCode == 53 && held.isEmpty
        let autoFloor = plainEscape ? presenter.shortcutAutoEscapeFloor() : 0
        let sameSessionWindow: (NSWindow?) -> Bool = { viewWindow in
            guard let viewWindow else { return false }
            if viewWindow === event.window { return true }
            guard let eventWindow = event.window else { return false }
            return presenter.hosts(eventWindow) && presenter.hosts(viewWindow)
                && (viewWindow === presenter.frontWindow || presenter.menus.entries.contains { $0.native?.window === viewWindow })
        }
        var best: NodeView?
        var bestRank = -1
        let responder = event.window?.firstResponder
        for node in nodes(where: { self.declarations($0).contains { $0.matches(event) && $0.permits(responder) } }) {
            guard !node.inert && sameSessionWindow(node.window) && node.window?.attachedSheet == nil
                && presenter.shortcutAdmits(node, key: keyName, held: held, focus: focus) else { continue }
            let rank = presenter.shortcutLayerRank(of: node)
            if autoFloor > 0 && rank < autoFloor { continue }
            if rank > bestRank { best = node; bestRank = rank }
        }
        guard let view = best else { return false }
        if !event.isARepeat && !view.disabled && !(view.id == settingsItem && openSettings(view)) { presenter.pressShortcut(view) }
        return true
    }
    fileprivate func menuEquivalent(_ item: NSMenuItem, matching event: NSEvent? = nil) -> String {
        guard let id = (item.representedObject as? NSNumber)?.uint32Value,
              let view = presenter?.views[id], !yielding.contains(ObjectIdentifier(item)),
              let shortcut = menuShortcut(view) else { return "" }
        if let event, !shortcut.matches(event) { return "" }
        // During a composition a chord without ⌘ is the input method's (`Presenter.passesComposition`).
        if let event, !shortcut.modifiers.contains(.command),
           ((event.window ?? NSApp.keyWindow)?.firstResponder as? NSTextInputClient)?.hasMarkedText() == true { return "" }
        return shortcut.keyEquivalent
    }
    package func sync() {
        if presenter?.session?.acceptsRouting == false { return }
        if let selected = DevMenu.session, selected.presenter !== presenter,
           let menu = viewMenu, menu.supermenu === NSApp.mainMenu { return }
        guard let fileMenu else { return }
        var file: [NSMenuItem] = []
        var application: [NSMenuItem] = []
        var navigation: [NSMenuItem] = []
        var editItems: [NSMenuItem] = []
        var pastes: [NSMenuItem] = []
        var viewItems: [NSMenuItem] = []
        var windowItems: [NSMenuItem] = []
        var helpItems: [NSMenuItem] = []
        var about: [NSMenuItem] = []
        var concealed: [NSMenuItem] = []
        var live: Set<UInt32> = []
        var chords: [(NSMenuItem, Shortcut?)] = []
        var idle: Set<ObjectIdentifier> = []
        appWide = []
        settingsItem = nil
        for view in nodes() {
            // One menu id; a status item is no menu's (LLP 1133.025 D4, D5: StatusItemsMac.swift).
            let placement = placement(view)
            if placement == "status" { continue }
            let shortcut = menuShortcut(view)
            guard shortcut != nil || placement != nil || presenter?.toolbar.contains(view) == true else { continue }
            view.rejectNativeActiveProperties(on: "NSMenuItem")
            live.insert(view.id)
            let item = items[view.id] ?? AccessibleMenuItem(title: "", action: #selector(activate(_:)), keyEquivalent: "")
            items[view.id] = item
            (item as? AccessibleMenuItem)?.owner = view
            item.title = title(view)
            // A symbol a button shows is its item's image (LLP 1069.011.000 D7).
            let symbol = view.isButton ? view.face?.symbol : nil
            if itemSymbols[view.id] != .some(symbol) {
                itemSymbols[view.id] = .some(symbol)
                item.image = symbol.flatMap { FaceSymbol.image($0) }
            }
            chords.append((item, shortcut))
            item.target = self
            item.representedObject = NSNumber(value: view.id)
            // `none`: no item to see, the chord a hidden key equivalent.
            item.isHidden = placement == "none"
            item.allowsKeyEquivalentWhenHidden = placement == "none"
            let settings = placement == nil && shortcut?.key == "," && shortcut?.modifiers == .command && applicationMenu != nil
            if settings || ["about", "app", "help"].contains(placement ?? "") { appWide.insert(view.id) }
            item.isEnabled = enabled(view)
            if !usable(view) { idle.insert(ObjectIdentifier(item)) }
            item.state = view.props["accessibilitySelected"] == "true" ? .on : .off
            // Placement follows declared semantics and standard chords, never
            // app names, test ids, or a second registry of commands.
            if let placement {
                switch placement {
                case "about": about.append(item)
                case "none": concealed.append(item)
                case "app": application.append(item)
                case "edit":
                    if shortcut?.isPasteVariant == true { pastes.append(item) }
                    else { editItems.append(item) }
                case "view": viewItems.append(item)
                case "go": navigation.append(item)
                case "window": windowItems.append(item)
                case "help": helpItems.append(item)
                default: file.append(item)
                }
            } else if shortcut?.key == ",", shortcut?.modifiers == .command, applicationMenu != nil {
                item.title = "Settings…"
                settingsItem = view.id
                application.append(item)
            } else if navigationMenu != nil, let shortcut, isNavigation(view, shortcut: shortcut) {
                navigation.append(item)
            } else if editMenu != nil, let shortcut, shortcut.isPasteVariant {
                pastes.append(item)
            } else if editMenu != nil, let shortcut, shortcut.isEdit {
                editItems.append(item)
            } else if viewMenu != nil, let shortcut, shortcut.isView {
                viewItems.append(item)
            } else {
                file.append(item)
            }
        }
        for id in Array(items.keys) where !live.contains(id) {
            if let item = items.removeValue(forKey: id) { item.menu?.removeItem(item) }
            itemSymbols.removeValue(forKey: id)
        }
        // AppKit keeps one item per chord in the bar: giving an item a chord
        // another has takes it from that one. So the host's items give theirs
        // up before the app's take them, and get them back only once no
        // command claims them (studio diary R16).
        // A command whose item more than its own `disabled` disables (inert,
        // behind a modal dialog or a cover, under a sheet) takes no key, so
        // it claims no chord: the host's item keeps it, as it does a key the
        // page leaves alone. A disabled one still takes its key.
        let taking = chords.filter { !idle.contains(ObjectIdentifier($0.0)) }
        let claimed = taking.compactMap { $0.1.map { ($0.keyEquivalent.lowercased(), $0.modifiers) } }
        let standing = taking.filter { !$0.0.isHidden }.compactMap { $0.1.map { ($0.keyEquivalent.lowercased(), $0.modifiers) } }
        rekey(rootProps("menuKeys"))
        release(keeping: claimed)
        claim(claimed)
        stepAside(standing: standing)
        let removals = Set(rootProps("menuRemove"))
        yielding = yielders(chords, idle: idle, claimed: claimed)
        for (item, shortcut) in chords {
            let shown = yielding.contains(ObjectIdentifier(item)) ? nil : shortcut
            item.keyEquivalent = shown?.keyEquivalent ?? ""
            item.keyEquivalentModifierMask = shown?.modifiers ?? []
        }
        if let windowMenu { place(windowItems, in: windowMenu, at: 0) }
        // After the menu's own items: AppKit's Send Feedback to Apple and
        // its separator lead Help, as in any Mac app (measured, macOS 26.6).
        if let helpMenu { place(helpItems, in: helpMenu, at: helpMenu.items.filter { item in !helpItems.contains { $0 === item } }.count) }
        if let editMenu { placeEdit(editItems, pastes: pastes, in: editMenu, removals: removals) }
        if let viewMenu {
            // A command standing in for Actual Size, Zoom In or Zoom Out takes
            // its place; the rest lead View.
            var top: [NSMenuItem] = []
            for item in viewItems {
                let chord = (item.keyEquivalent.lowercased(), item.keyEquivalentModifierMask)
                guard let host = unbound.first(where: { host, key, mask in
                    host.target is ZoomMenuTarget && host.menu === viewMenu && host.identifier != DevMenu.zoomAlternate
                        && replaced.contains { $0 === host } && Self.answers(host, key: key, mask, to: chord)
                })?.0 else { top.append(item); continue }
                if item.menu !== viewMenu || viewMenu.index(of: item) != viewMenu.index(of: host) {
                    item.menu?.removeItem(item)
                    viewMenu.insertItem(item, at: viewMenu.index(of: host))
                }
            }
            if !top.isEmpty { top.append(viewSeparator) } else { viewSeparator.menu?.removeItem(viewSeparator) }
            place(top, in: viewMenu, at: 0)
            // Show Sidebar is a window with a sidebar's (LLP 1115.002 D3).
            for item in viewMenu.items where item.action == #selector(NSSplitViewController.toggleSidebar(_:)) {
                item.isHidden = presenter?.sidebar.installed != true
            }
            for item in viewMenu.items where item.action == #selector(NSSplitViewController.toggleInspector(_:)) {
                item.isHidden = presenter?.navigation.stackSplit.hasInspector != true
            }
        }
        // Reconcile only our own items. In particular, Open… and Close must
        // survive the next plan batch. Existing command objects stay stable.
        if !file.isEmpty { file.append(fileSeparator) } else { fileSeparator.menu?.removeItem(fileSeparator) }
        // Concealed commands first: hidden, they leave File as it looks.
        place(concealed + file, in: fileMenu, at: 0)
        if let applicationMenu {
            // Directly under About, as Check for Updates… is in apps that
            // update themselves; the rest after its separator, with Settings….
            place(about, in: applicationMenu, at: min(1, applicationMenu.numberOfItems))
            if !application.isEmpty { application.append(settingsSeparator) }
            else { settingsSeparator.menu?.removeItem(settingsSeparator) }
            place(application, in: applicationMenu, at: min(2 + about.count, applicationMenu.numberOfItems))
        }
        if let navigationMenu {
            // The host's own Back (LLP 1115.000 D5.1) leads the menu while
            // the app has a navigation root, unless an app command took its
            // ⌘[ and stands in for it (`claim`).
            let own = navigationMenu.items.filter { !($0.target is ShortcutHost) }
            let routed = presenter?.carrying("navigationBack").isEmpty == false
            for item in own { setHidden(item, !routed || replaced.contains { $0 === item }) }
            // History commands precede destinations regardless of where the
            // toolbar sits in the authored tree, each beside the host's item
            // it may stand in for, so Back reads before Forward as Safari's
            // and Finder's do; destinations keep tree order.
            let history = navigation.filter { $0.keyEquivalentModifierMask == .command && ["[", "]"].contains($0.keyEquivalent) }
            let chord = { (key: String) in own.filter { Self.hostChord($0) == key } + history.filter { $0.keyEquivalent == key } }
            let rest = own.filter { item in Self.hostChord(item) == nil }
            navigation = chord("[") + chord("]") + rest + navigation.filter { item in !history.contains(where: { $0 === item }) }
            place(navigation, in: navigationMenu, at: 0)
        }
        for menu in [fileMenu, applicationMenu, navigationMenu, editMenu, viewMenu, windowMenu, helpMenu] {
            (menu as? ShortcutMenu)?.removeStandardItems(removals)
        }
        // This sync's removals hold their items only now.
        let settled = yielders(chords, idle: idle, claimed: claimed)
        if settled != yielding {
            for (item, shortcut) in chords where settled.contains(ObjectIdentifier(item)) != yielding.contains(ObjectIdentifier(item)) {
                let shown = settled.contains(ObjectIdentifier(item)) ? nil : shortcut
                item.keyEquivalent = shown?.keyEquivalent ?? ""
                item.keyEquivalentModifierMask = shown?.modifiers ?? []
            }
            yielding = settled
        }
        // Go shows while it has an item to show, Back once `back` removed it.
        if let navigationMenu {
            navigationMenu.supermenu?.items.first(where: { $0.submenu === navigationMenu })?.isHidden = navigationMenu.items.allSatisfy(\.isHidden)
        }
        // What a removal restored, a command still stands in for.
        for item in replaced where !item.isHidden { item.isHidden = true }
        // View's zoom group keeps its separator while it shows an item.
        if let viewMenu, let separator = viewMenu.items.first(where: { $0.identifier == DevMenu.zoomSeparator }) {
            let start = viewSeparator.menu === viewMenu ? viewMenu.index(of: viewSeparator) + 1 : 0, end = viewMenu.index(of: separator)
            separator.isHidden = start >= end || !viewMenu.items[start..<end].contains { !$0.isHidden && !$0.isSeparatorItem }
        }
        // Develop goes from the bar; its chords stay, as a hidden menu's do.
        fileMenu.supermenu?.items.first { $0.identifier == DevMenu.removable["develop"] }?.isHidden = removals.contains("develop")
    }
    /// Edit's commands (studio diary R16), where Apple's HIG puts them: one
    /// whose chord is a host item's own — Undo ⌘Z, Redo ⇧⌘Z, Cut, Copy,
    /// Paste, Select All — stands in its place, the host's hidden while it
    /// does (`claim`), so Edit ▸ Undo is the app's "Undo Move" whatever has
    /// the focus, as its ⌘Z already is; a paste variant follows Paste, as
    /// Paste and Match Style does; the rest follow Select All, after a
    /// separator, ahead of Speech and of what AppKit appends.
    private func placeEdit(_ commands: [NSMenuItem], pastes: [NSMenuItem], in menu: NSMenu, removals: Set<String>) {
        var extra: [NSMenuItem] = []
        // A removed submenu (`find`) holds no command: it would not show.
        let removedSubmenu = { (sub: NSMenu?) in
            menu.items.first { $0.submenu === sub }.flatMap(ShortcutMenu.standardID).map(removals.contains) == true
        }
        for item in commands {
            // In Edit or in its Find submenu, where the host's item was.
            if let host = unbound.first(where: { host, key, mask in
                (host.menu === menu || host.menu?.supermenu === menu && !removedSubmenu(host.menu)) && replaced.contains { $0 === host }
                    && Self.same((key.lowercased(), mask), (item.keyEquivalent.lowercased(), item.keyEquivalentModifierMask))
            })?.0, let into = host.menu {
                if item.menu !== into || into.index(of: item) != into.index(of: host) {
                    item.menu?.removeItem(item)
                    into.insertItem(item, at: into.index(of: host))
                }
            } else {
                extra.append(item)
            }
        }
        for item in pastes + [editSeparator] + extra { item.menu?.removeItem(item) }
        // After the host's own item: past the command standing in for it.
        let after = { (action: Selector) in menu.items.firstIndex { $0.action == action && !($0.target is ShortcutHost) }.map { $0 + 1 } }
        var rest = extra
        if let start = after(#selector(NSText.paste(_:))) {
            for (offset, item) in pastes.enumerated() { menu.insertItem(item, at: start + offset) }
        } else {
            rest = pastes + extra
        }
        guard !rest.isEmpty else { return }
        let start = after(#selector(EditMenuTarget.selectAll(_:))) ?? menu.numberOfItems
        for (offset, item) in ([editSeparator] + rest).enumerated() { menu.insertItem(item, at: start + offset) }
    }
    /// The words of a root's menu declaration.
    private func rootProps(_ name: String) -> [String] {
        (presenter?.root.subviews ?? []).compactMap { ($0 as? NodeView)?.props[name] }
            .flatMap { $0.split(whereSeparator: \.isWhitespace).map(String.init) }
    }
    /// Sets the chord of each host item the root's `-exact-menu-keys` names
    /// (`close-window=<chord>`, or `=none` for no chord), and gives an item
    /// the root no longer names the chord it was built with. While a command
    /// holds the item's chord (`claim`), the new chord is the one `release`
    /// gives back.
    private func rekey(_ pairs: [String]) {
        var declared: [String: (String, NSEvent.ModifierFlags)] = [:]
        for pair in pairs {
            guard let split = pair.firstIndex(of: "=") else { continue }
            let chord = pair[pair.index(after: split)...]
            if chord == "none" { declared[String(pair[..<split])] = ("", []) }
            else if let shortcut = Shortcut(chord) { declared[String(pair[..<split])] = (shortcut.keyEquivalent, shortcut.modifiers) }
        }
        guard !declared.isEmpty || !rekeyed.isEmpty, let bar = fileMenu?.supermenu else { return }
        var menus = bar.items.compactMap(\.submenu)
        while let menu = menus.popLast() {
            for host in menu.items where !(host.target is ShortcutHost) {
                if let sub = host.submenu { menus.append(sub) }
                let held = rekeyed.firstIndex { $0.0 === host }
                let wanted = ShortcutMenu.standardID(host).flatMap { declared[$0] }
                guard held != nil || wanted != nil else { continue }
                let claimed = unbound.firstIndex { $0.0 === host }
                let built = held.map { (rekeyed[$0].1, rekeyed[$0].2) }
                    ?? claimed.map { (unbound[$0].1, unbound[$0].2) } ?? (host.keyEquivalent, host.keyEquivalentModifierMask)
                if held == nil { rekeyed.append((host, built.0, built.1)) } else if wanted == nil { rekeyed.remove(at: held!) }
                let (key, mask) = wanted ?? built
                if let claimed { unbound[claimed].1 = key; unbound[claimed].2 = mask; continue }
                if host.keyEquivalent != key { host.keyEquivalent = key }
                if host.keyEquivalentModifierMask != mask { host.keyEquivalentModifierMask = mask }
            }
        }
    }
    /// The host's items whose chord no command claims any longer get it
    /// back, and come back into view.
    private func release(keeping claimed: [(String, NSEvent.ModifierFlags)]) {
        unbound.removeAll { host, key, mask in
            guard !claimed.contains(where: { Self.answers(host, key: key, mask, to: $0) }) else { return false }
            host.keyEquivalent = key
            host.keyEquivalentModifierMask = mask
            setHidden(host, host.identifier == DevMenu.zoomAlternate)
            replaced.removeAll { $0 === host }
            return true
        }
    }
    /// The idle commands' items to show no chord. AppKit's lookup stops at
    /// the first item with the chord, enabled or not, so one shows none that
    /// a usable command claims or that a host item answers in the lookup:
    /// shown or hidden (a hidden item's chord still works), but not one a
    /// removal holds.
    private func yielders(_ chords: [(NSMenuItem, Shortcut?)], idle: Set<ObjectIdentifier>,
                          claimed: [(String, NSEvent.ModifierFlags)]) -> Set<ObjectIdentifier> {
        guard !idle.isEmpty else { return [] }
        let menus = [fileMenu, applicationMenu, navigationMenu, editMenu, viewMenu, windowMenu, helpMenu].compactMap { $0 as? ShortcutMenu }
        let held = hostItems().filter { item in !item.keyEquivalent.isEmpty && !menus.contains { $0.silences(item) } }
        return Set(chords.filter { item, shortcut in
            guard idle.contains(ObjectIdentifier(item)), let shortcut else { return false }
            let chord = (shortcut.keyEquivalent.lowercased(), shortcut.modifiers)
            return claimed.contains { Self.same($0, chord) }
                || held.contains { Self.answers($0, key: $0.keyEquivalent, $0.keyEquivalentModifierMask, to: chord) }
        }.map { ObjectIdentifier($0.0) })
    }
    /// The host's own items, in every menu of the bar.
    private func hostItems() -> [NSMenuItem] {
        guard let bar = fileMenu?.supermenu else { return [] }
        var menus = bar.items.compactMap(\.submenu), found: [NSMenuItem] = []
        while let menu = menus.popLast() {
            for host in menu.items where !(host.target is ShortcutHost) {
                if let sub = host.submenu { menus.append(sub) }
                found.append(host)
            }
        }
        return found
    }
    /// No chord twice in the bar: a host item whose chord a command declares
    /// gives it up and keeps its place (File ▸ New Window beside the app's
    /// ⌘N, Develop ▸ App Info beside its ⌘D) — or, for Edit's own roles,
    /// steps aside for the command (`placeEdit`), as Go ▸ Back does for the
    /// app's own ⌘[ (LLP 1115.000 D5.1).
    private func claim(_ claimed: [(String, NSEvent.ModifierFlags)]) {
        guard let bar = fileMenu?.supermenu else { return }
        var menus = bar.items.compactMap(\.submenu)
        while let menu = menus.popLast() {
            for host in menu.items where !(host.target is ShortcutHost) {
                if let sub = host.submenu { menus.append(sub) }
                let (key, mask) = (host.keyEquivalent, host.keyEquivalentModifierMask)
                guard !key.isEmpty, claimed.contains(where: { Self.answers(host, key: key, mask, to: $0) }) else { continue }
                unbound.append((host, key, mask))
                host.keyEquivalent = ""
            }
        }
    }
    /// Edit's own roles, Go ▸ Back and View's zoom step aside for a command
    /// that stands in for them, and come back for one concealed (`none`),
    /// which takes the chord, not the place: decided again on every sync.
    private func stepAside(standing: [(String, NSEvent.ModifierFlags)]) {
        for (host, key, mask) in unbound {
            guard let menu = host.menu, ((menu === editMenu || menu.supermenu === editMenu) && Self.standsIn(host))
                || host.target is GoMenuTarget || host.target is ZoomMenuTarget else { continue }
            let stands = standing.contains { Self.answers(host, key: key, mask, to: $0) }
            replaced.removeAll { $0 === host }
            if stands { replaced.append(host) }
            setHidden(host, stands || host.identifier == DevMenu.zoomAlternate)
        }
    }
    /// Shows or hides one of the host's own items, or, while a removal
    /// holds it, sets what the removal's end gives back.
    private func setHidden(_ item: NSMenuItem, _ hidden: Bool) {
        let menus = [fileMenu, applicationMenu, navigationMenu, editMenu, viewMenu, windowMenu, helpMenu].compactMap { $0 as? ShortcutMenu }
        guard !menus.contains(where: { $0.holdHidden(item, hidden) }) else { return }
        if item.isHidden != hidden { item.isHidden = hidden }
    }
    /// The host's Edit items an app command may stand in for.
    private static let editRoles: Set<Selector> = [Selector(("undo:")), Selector(("redo:")), #selector(NSText.cut(_:)),
                                                   #selector(NSText.copy(_:)), #selector(NSText.paste(_:)), #selector(NSTextView.pasteAsPlainText(_:)),
                                                   #selector(EditMenuTarget.selectAll(_:))]
    /// Edit ▸ Find's Find…, Find Next and Find Previous: an app's ⌘F, ⌘G,
    /// ⇧⌘G stands in for them there (LLP 1115 D8).
    private static let findRoles = Set([NSTextFinder.Action.showFindInterface, .nextMatch, .previousMatch].map(\.rawValue))
    private static func standsIn(_ host: NSMenuItem) -> Bool {
        guard let action = host.action else { return false }
        return editRoles.contains(action) || action == #selector(NSResponder.performTextFinderAction(_:)) && findRoles.contains(host.tag)
    }
    private static let chordMask: NSEvent.ModifierFlags = [.command, .shift, .option, .control]
    private static func same(_ a: (String, NSEvent.ModifierFlags), _ b: (String, NSEvent.ModifierFlags)) -> Bool {
        a.0 == b.0 && a.1.intersection(chordMask) == b.1.intersection(chordMask)
    }
    /// Whether the host's `item`, whose chord is `key` with `mask`, answers
    /// a command's chord: the same one, or for Zoom In's ⌘+ any ⌘= or ⌘+,
    /// which AppKit sends it with or without ⇧.
    private static func answers(_ item: NSMenuItem, key: String, _ mask: NSEvent.ModifierFlags, to chord: (String, NSEvent.ModifierFlags)) -> Bool {
        if item.target is ZoomMenuTarget, key == "+" {
            return ["=", "+"].contains(chord.0) && chord.1.intersection([.command, .option, .control]) == .command
        }
        return !key.isEmpty && same((key.lowercased(), mask), (chord.0.lowercased(), chord.1))
    }
    /// The chord of the host's Go ▸ Back or Forward, whether or not a command took it.
    private static func hostChord(_ item: NSMenuItem) -> String? {
        guard item.target is GoMenuTarget else { return nil }
        return item.action == #selector(GoMenuTarget.forward(_:)) ? "]" : "["
    }
    private func place(_ items: [NSMenuItem], in menu: NSMenu, at start: Int) {
        for (offset, item) in items.enumerated() {
            let index = start + offset
            if item.menu !== menu || menu.index(of: item) != index {
                item.menu?.removeItem(item)
                menu.insertItem(item, at: min(index, menu.numberOfItems))
            }
        }
    }
    private func isNavigation(_ view: NodeView, shortcut: Shortcut) -> Bool {
        if shortcut.modifiers == .command, shortcut.key == "[" || shortcut.key == "]" { return true }
        guard view.props["accessibilityRole"] == "tab" else { return false }
        var ancestor = view.superview
        while let parent = ancestor {
            if let node = parent as? NodeView, node.props["accessibilityRole"] == "tablist" { return true }
            ancestor = parent.superview
        }
        return false
    }
    private func title(_ view: NodeView) -> String {
        if let label = view.props["accessibilityLabel"] { return label }
        // A native button's children are its face, not views (LLP 1069.011.000 D1).
        if view.isNativeButton { return view.face?.title ?? "" }
        if view.kind == "text" { return view.paragraphSpec().runs.map(\.text).joined() }
        return view.childNodes.map(title).filter { !$0.isEmpty }.joined(separator: " ")
    }
    /// A window's command is enabled while its window is key with no sheet
    /// and no modal dialog over the button. One in the app menu or Help is
    /// the app's (LLP 1021 §5.3): enabled whatever window is key, under a
    /// sheet and under a modal dialog, as Settings… and Check for Updates…
    /// are in a hand-built Mac app; `disabled`, `inert` and a full-screen
    /// route's cover over the button still disable it.
    private func enabled(_ view: NodeView, key: Bool = false) -> Bool { !view.disabled && usable(view, key: key) }
    /// Whether `view`'s item would be enabled but for the command's own
    /// `disabled`.
    private func usable(_ view: NodeView, key: Bool = false) -> Bool {
        if appWide.contains(view.id) { return !view.authoredInert && presenter?.coverBlocks(view) != true }
        return !view.inert && (!key || view.window === NSApp.keyWindow) && view.window?.attachedSheet == nil
    }
    package func validateMenuItem(_ item: NSMenuItem) -> Bool {
        // AppKit validates every item of a menu it updates, in each
        // key-equivalent pass as well: look up this one command.
        guard let presenter, presenter.session?.acceptsRouting != false,
              let id = (item.representedObject as? NSNumber)?.uint32Value,
              let view = presenter.views[id], isCommand(view, presenter) else { return false }
        return enabled(view, key: true)
    }
    @objc private func activate(_ item: NSMenuItem) {
        guard validateMenuItem(item), let id = (item.representedObject as? NSNumber)?.uint32Value else { return }
        // Menu selection by keyboard need not use the declared equivalent.
        // AppKit owns that selection; repeat and composition still cannot fire
        // it, nor a chord that ended one (`Presenter.endComposition`, #140).
        if let event = ShortcutMenu.lookingUp ?? NSApp.currentEvent, event.type == .keyDown,
           event.isARepeat || (NSApp.keyWindow?.firstResponder as? NSTextInputClient)?.hasMarkedText() == true
            || presenter?.endedComposition(event) == true { return }
        guard let view = presenter?.views[id] else { return }
        if id == settingsItem, openSettings(view) { return }
        presenter?.pressShortcut(view, appWide: appWide.contains(id))
    }

    /// A Settings… link that names no `target` opens the window named
    /// `settings` at its route, or brings it forward where it is (LLP
    /// 1030.004 D5). An authored `target`, or a command that runs an
    /// action, is pressed as any other.
    private func openSettings(_ view: NodeView) -> Bool {
        guard view.props["target"] == nil, let url = view.defaultLink, url.hasPrefix("/"), !url.hasPrefix("//"),
              let session = presenter?.session, let open = session.openWindow, session.runtime.routeMatches(url) else { return false }
        open(url, "settings", true)
        return true
    }
}
#endif
