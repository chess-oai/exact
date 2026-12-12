// DOM's clipboard events (spreadsheet F4, F14): ⌘C, ⌘X and ⌘V — the Edit
// menu's copy:, cut: and paste:, or a hardware keyboard's on iPadOS — reach
// the focused node as `copy`, `cut` and `paste`, the nearest node with a
// handler (itself or an ancestor) hearing them, as on the web. A paste
// carries the pasteboard's plain text and its files (`clipboardData.files`,
// PastedFiles.swift); a copy or cut none, its action writing the pasteboard
// (`copyText`). With no handler a cut or paste is
// not this node's, so the responder chain goes on; a copy is the text
// selection's, as before.
// A text field's or text area's own editing (its field editor, NSTextView,
// UITextField, UITextView) fires them too, before its own cut, copy or
// paste, which an action that calls `preventDefault()` cancels, as the DOM's
// default action is.
#if os(macOS)
import AppKit
#else
import UIKit
#endif

extension NodeView {
    #if !os(macOS)
    func trackClipboardHandlers(_ listening: Bool) {
        let listening = listening && presenter != nil && !handlers.isDisjoint(with: Self.clipboardEvents)
        guard listening != clipboardListening else { return }
        presenter?.clipboardHandlerCount += listening ? 1 : -1
        clipboardListening = listening
    }
    #endif

    static let clipboardEvents: Set<String> = ["copy", "cut", "paste"]

    /// The handlers that make a node focusable: the web's rule that only a
    /// focusable element hears these (a clipboard event goes to the focus).
    static let focusEvents: Set<String> = ["focus", "blur", "key", "keyup", "copy", "cut", "paste"]

    /// Whether this node's handlers make it focusable. The first root hears
    /// a key and the clipboard with nothing focused (`Presenter.keyRoot`),
    /// so those handlers alone do not make it so: as a Tab stop it would
    /// take the focus at every click on the page's text. Beside a `press`,
    /// `focus` or `blur` handler they count as on any node, and the root is
    /// the stop the web's `tab_stop` makes it
    /// (host/web/src/element_semantic.rs). Not on tvOS, where a node hears
    /// the remote only as the focus.
    var hearsFocusEvents: Bool {
        #if !os(tvOS)
        if presenter?.keyRoot === self, handlers.isDisjoint(with: ["focus", "blur", "press"]) { return false }
        #endif
        return !handlers.isDisjoint(with: Self.focusEvents)
    }

    /// The event an edit action is, and the node that hears it here. A
    /// field's or text area's is its editor's (`fieldClipboard`).
    func clipboardTarget(_ action: Selector) -> (kind: UInt32, node: NodeView)? {
        guard field == nil, textArea == nil else { return nil }
        return clipboardHearer(action)
    }

    /// The event `action` is and its nearest handler, the node or an ancestor.
    func clipboardHearer(_ action: Selector) -> (kind: UInt32, node: NodeView)? {
        #if !os(macOS)
        if let presenter, presenter.clipboardHandlerCount == 0 { return nil }
        #endif
        let kinds: [(Selector, String, UInt32)] = [(#selector(copy(_:)), "copy", 32), (#selector(cut(_:)), "cut", 33), (#selector(paste(_:)), "paste", 34)]
        guard let (_, name, kind) = kinds.first(where: { $0.0 == action }) else { return nil }
        #if os(macOS)
        let chain = sequence(first: self as NSView, next: \.superview)
        #else
        #if DEBUG
        presenter?.clipboardAncestryWalks += 1
        #endif
        // Up the logical ancestry, out of a presentation too (LLP 1123 D2)
        let chain = presenter?.logicalAncestry(of: self) ?? sequence(first: self as UIView, next: \.superview)
        #endif
        guard let node = chain.lazy.compactMap({ $0 as? NodeView }).first(where: { $0.handlers.contains(name) && !$0.disabled }) else { return nil }
        return (kind, node)
    }

    /// The `copy`, `cut` or `paste` this field's or text area's editor is
    /// about to perform, heard by the nearest handler (the node or an
    /// ancestor), the paste with the pasteboard's text and files or `text`
    /// and `board`'s in their place. True when an action called
    /// `preventDefault()`: the editor skips its own cut, copy or paste, as
    /// the DOM's default is cancelled.
    func fieldClipboard(_ action: Selector, text: String? = nil, board: Pasteboard? = nil, files: [String]? = nil) -> Bool {
        guard let presenter, let (kind, node) = clipboardHearer(action) else { return false }
        presenter.defaultPrevented = false
        if kind == 34 { node.sendPaste(text: text, board: board ?? (text == nil ? Self.generalPasteboard : nil), files: files) } else { presenter.clipboard(node.id, kind, "") }
        let prevented = presenter.defaultPrevented
        presenter.defaultPrevented = false
        return prevented
    }

    /// A text view's cut copies through its own `copy(_:)`, which is no
    /// second event.
    private static var cutting = false

    /// An editor's `action` (its copy, cut or paste): the event first, then
    /// `perform`, the editor's own, unless an action prevented it.
    static func fieldEdit(_ owner: NodeView?, _ action: Selector, board: Pasteboard? = nil, files: [String]? = nil, _ perform: () -> Void) {
        if cutting || owner?.fieldClipboard(action, board: board, files: files) != true {
            let outer = cutting
            cutting = cutting || action == #selector(cut(_:))
            defer { cutting = outer }
            if let fields = owner?.presenter?.fieldSelections, action != #selector(copy(_:)) {
                fields.withIntent(owner, action == #selector(paste(_:)) ? "insertFromPaste" : "deleteByCut", perform)
            } else { perform() }
        }
    }

    static var generalPasteboard: Pasteboard? {
        #if os(tvOS)
        nil // tvOS has no pasteboard.
        #else
        .general
        #endif
    }

    /// Deliver `action` with the pasteboard's text and files (a paste's), or
    /// `text` and `board`'s in their place (the agent's `type <id> paste …`):
    /// whether a node heard it.
    @discardableResult
    func clipboard(_ action: Selector, text: String? = nil, board: Pasteboard? = nil) -> Bool {
        guard let (kind, node) = clipboardTarget(action) else { return false }
        if kind == 34 { node.sendPaste(text: text, board: board ?? (text == nil ? Self.generalPasteboard : nil)) } else { presenter?.clipboard(node.id, kind, "") }
        return true
    }

    #if os(macOS)
    /// Unheard, a copy is the text selection's (`TextSelection`).
    @objc func copy(_ sender: Any?) { if !clipboard(#selector(copy(_:))) { presenter?.selection.copy() } }
    @objc func cut(_ sender: Any?) { clipboard(#selector(cut(_:))) }
    @objc func paste(_ sender: Any?) { clipboard(#selector(paste(_:))) }
    /// Paste and Match Style is a `paste`, as Chrome fires it.
    @objc func pasteAsPlainText(_ sender: Any?) { clipboard(#selector(paste(_:))) }
    /// A cut or paste is this node's only while a node hears it.
    package override func responds(to aSelector: Selector!) -> Bool {
        if [#selector(cut(_:)), #selector(paste(_:))].contains(aSelector) { return clipboardTarget(aSelector) != nil }
        if aSelector == #selector(pasteAsPlainText(_:)) { return clipboardTarget(#selector(paste(_:))) != nil }
        return super.responds(to: aSelector)
    }
    /// Paste and Paste and Match Style in a field's or text area's editor
    /// (`TextArea`, `FieldEditor`): one `paste`, the same for both, as the
    /// DOM fires it, then the editor's own (`perform`) unless an action
    /// prevented it, and only when the editor reads a type the pasteboard
    /// holds: image data alone, which a plain editor cannot take, inserts
    /// nothing and does not beep.
    static func fieldPaste(_ owner: NodeView?, _ editor: NSTextView, _ perform: () -> Void) {
        fieldEdit(owner, #selector(paste(_:))) {
            if NSPasteboard.general.availableType(from: editor.readablePasteboardTypes) != nil { perform() }
        }
    }
    /// Whether `item` (Paste, Paste and Match Style) is enabled at this
    /// field although its editor reads nothing on the pasteboard: a `paste`
    /// handler at it or above hears the files or image data there, as
    /// Chrome's Paste is enabled for them (`clipboardData.files`).
    func pastesFiles(_ item: NSMenuItem) -> Bool {
        [#selector(NSText.paste(_:)), #selector(NSTextView.pasteAsPlainText(_:))].contains(item.action)
            && clipboardHearer(#selector(paste(_:))) != nil && Self.holdsFiles(.general)
    }
    #else
    // UIView implements none of the three: forwarding an unheard one to
    // super raised doesNotRecognizeSelector (a field's Cut, empty, crashed).
    /// Unheard, a copy is the text selection's, as on the Mac: the edit
    /// menu's Copy over text its author made selectable (`ExactTextSelection`).
    package override func copy(_ sender: Any?) { if !clipboard(#selector(copy(_:))) { copySelectedText() } }
    package override func cut(_ sender: Any?) { clipboard(#selector(cut(_:))) }
    package override func paste(_ sender: Any?) { clipboard(#selector(paste(_:))) }
    package override func selectAll(_ sender: Any?) { selectAllSelectedText() }
    /// Dispatch a `copy` handler on this node or an ancestor; true when heard.
    package func dispatchCopy() -> Bool { clipboard(#selector(copy(_:))) }
    /// A copy, cut or paste is this node's only while a node hears it, a copy
    /// while text of it is selected, and Select All while a partial text
    /// selection is active; UIResponder's default would otherwise claim them.
    package override func canPerformAction(_ action: Selector, withSender sender: Any?) -> Bool {
        if action == #selector(copy(_:)), hasSelectedText { return true }
        if action == #selector(selectAll(_:)) { return canSelectAllText }
        if [#selector(copy(_:)), #selector(cut(_:)), #selector(paste(_:))].contains(action) { return clipboardTarget(action) != nil }
        return super.canPerformAction(action, withSender: sender)
    }
    #if os(iOS)
    /// Whether this field or text area accepts edits (neither disabled nor read-only).
    var fieldIsEditable: Bool {
        !disabled && props["editable"] != "false" && (field?.isEnabled ?? true) && (textArea?.isEditable ?? true)
    }
    /// A paste listener can receive images or file URLs that a plain editor cannot insert.
    /// Query only metadata (`hasImages`, `hasURLs`); reading `urls` while validating the edit
    /// menu triggers iOS's paste alert before the person pastes. UIKit writes both web and
    /// file URLs as `public.url`, so file URLs are separated at the paste itself (`pasteClaim`).
    /// https://developer.apple.com/documentation/uikit/uipasteboard#Using-pasteboards
    func pastesFiles(_ action: Selector, on board: UIPasteboard? = nil) -> Bool {
        guard isPasteAction(action), clipboardHearer(#selector(paste(_:))) != nil else { return false }
        let board = board ?? .general
        return board.hasImages || board.hasURLs
    }
    /// Metadata-only check for attachments a read-only single-line field can decline
    /// without blocking web links (images, including image+text, and `public.file-url`).
    func pastesDeclaredAttachment(_ action: Selector, on board: UIPasteboard? = nil) -> Bool {
        guard isPasteAction(action), clipboardHearer(#selector(paste(_:))) != nil else { return false }
        let board = board ?? .general
        return board.hasImages || (board.hasURLs && board.types(forItemSet: nil)?.contains(where: { $0.contains("public.file-url") }) == true)
    }
    private func isPasteAction(_ action: Selector) -> Bool {
        [#selector(UIResponderStandardEditActions.paste(_:)), #selector(UIResponderStandardEditActions.pasteAndMatchStyle(_:))].contains(action)
    }
    private var hasSelectedText: Bool { presenter?.textSelection.hasSelection(in: self) == true }
    private var canSelectAllText: Bool { presenter?.textSelection.canSelectAll(in: self) == true }
    private func copySelectedText() { presenter?.textSelection.copy(self) }
    private func selectAllSelectedText() { presenter?.textSelection.selectAll(self) }
    #else
    private var hasSelectedText: Bool { false } // tvOS has no text selection
    private var canSelectAllText: Bool { false }
    private func copySelectedText() {}
    private func selectAllSelectedText() {}
    #endif
    #endif
}

#if os(macOS)
extension NodeView: NSMenuItemValidation {
    /// Edit ▸ Copy while text is selected or a node from this one up hears
    /// it, as an `NSTextView` dims Copy for an empty selection and iOS's
    /// `canPerformAction` answers; any other item as if unvalidated.
    package func validateMenuItem(_ item: NSMenuItem) -> Bool {
        guard item.action == #selector(copy(_:)) else { return true }
        return clipboardTarget(#selector(copy(_:))) != nil || presenter?.selection.selectedText().isEmpty == false
    }
}

/// Edit ▸ Cut, Copy, Paste and Paste and Match Style while nothing holds the
/// focus (the window is its own first responder, or the session's view is):
/// the DOM sends them to `<body>`, so the first root's `cut`, `copy` or
/// `paste` handler hears them (`Presenter.keyRoot`), and the menu item is
/// enabled while one does. `ExactView` puts it after its window in the
/// responder chain, so it is asked only when no view took the action, and
/// takes none while a node or another session has the focus.
final class RootEdits: NSResponder, NSMenuItemValidation {
    weak var presenter: Presenter?
    private weak var joinedWindow: NSWindow?
    private static let events: [Selector: Selector] = [
        #selector(NodeView.copy(_:)): #selector(NodeView.copy(_:)), #selector(NodeView.cut(_:)): #selector(NodeView.cut(_:)),
        #selector(NodeView.paste(_:)): #selector(NodeView.paste(_:)), #selector(NSTextView.pasteAsPlainText(_:)): #selector(NodeView.paste(_:)),
    ]
    /// The event `action` is and the root that hears it, while nothing is focused.
    func hearer(_ action: Selector?) -> (event: Selector, root: NodeView)? {
        guard let action, let event = Self.events[action], let presenter, let root = presenter.keyRoot,
              let window = joinedWindow ?? root.window, presenter.windowHoldsFocus(window), root.clipboardHearer(event)?.node === root else { return nil }
        // Of several sessions in one window, the one whose keys these are (`ExactView.ownsShortcutFocus`).
        if let view = presenter.session?.view, !view.ownsShortcutFocus(in: window) { return nil }
        return (event, root)
    }
    /// Delivers `action` at the root: whether it heard it.
    @discardableResult
    func perform(_ action: Selector) -> Bool {
        guard let (event, root) = hearer(action) else { return false }
        root.clipboard(event)
        return true
    }
    override func responds(to aSelector: Selector!) -> Bool {
        if Self.events[aSelector] != nil { return hearer(aSelector) != nil }
        return super.responds(to: aSelector)
    }
    @objc func copy(_ sender: Any?) { perform(#selector(NodeView.copy(_:))) }
    @objc func cut(_ sender: Any?) { perform(#selector(NodeView.cut(_:))) }
    @objc func paste(_ sender: Any?) { perform(#selector(NodeView.paste(_:))) }
    @objc func pasteAsPlainText(_ sender: Any?) { perform(#selector(NSTextView.pasteAsPlainText(_:))) }
    func validateMenuItem(_ item: NSMenuItem) -> Bool { hearer(item.action) != nil }
    /// Follows `window` in its responder chain, once.
    func join(_ window: NSWindow) {
        joinedWindow = window
        var at: NSResponder? = window.nextResponder
        while let r = at { if r === self { return }; at = r.nextResponder }
        nextResponder = window.nextResponder
        window.nextResponder = self
    }
    /// Leaves `window`'s responder chain.
    func leave(_ window: NSWindow?) {
        var at: NSResponder? = window
        while let r = at {
            if r.nextResponder === self { r.nextResponder = nextResponder; break }
            at = r.nextResponder
        }
        nextResponder = nil
        joinedWindow = nil
    }
}
#endif

/// A captured leave shares this with the enter that may still be queued.
package final class DragEnterDelivery {
    fileprivate var delivered = false
    package init() {}
}

extension Presenter {
    /// A queued hover event belongs to the mount that heard the drag.
    @discardableResult
    package func dragHoverEvent(
        _ node: NodeView, _ kind: UInt32, _ line: String, enter: DragEnterDelivery? = nil,
        leaveAfter: DragEnterDelivery? = nil, still: @escaping (NodeView) -> Bool
    ) -> Bool {
        let id = node.id, incarnation = node.incarnation
        guard views[id] === node, still(node) else { return false }
        #if os(macOS)
        guard !resetting else { return false }
        #endif
        send(id) { [weak self, weak node] in
            guard let self, let node, views[id] === node, node.incarnation == incarnation,
                  still(node), leaveAfter?.delivered != false, let onClipboard else { return }
            assert((enter == nil || kind == 55) && (leaveAfter == nil || kind == 56))
            enter?.delivered = true
            onClipboard(id, kind, line)
        }
        return true
    }

    /// Build the drop line only after the taker survives the batch. Building it can keep documents.
    package func drop(_ id: UInt32, payload: @escaping () -> String?, settled: @escaping (Bool) -> Void) {
        guard let node = views[id], onDrop != nil else { return settled(false) }
        let incarnation = node.incarnation
        let deliver = { [weak self, weak node] in
            guard let self, let node, views[id] === node, node.incarnation == incarnation,
                  node.handlers.contains("drop"), !node.inert, !node.disabled,
                  let onDrop, let line = payload() else { return settled(false) }
            settled(onDrop(id, line))
        }
        #if os(macOS)
        guard !resetting else { return settled(false) }
        guard applying else { return deliver() }
        waiting.append((id, deliver, { settled(false) }))
        #else
        guard applying else { navigation.finishBootOwner(); return deliver() }
        // The person's act it is sent in, which it lands as part of, or which its dropping releases (`send`)
        let act = session?.carryAct()
        waiting.append((id, { [weak self] in
            self?.session?.resumeAct(act, deliver) ?? deliver()
        }, { [weak self] in self?.session?.releaseAct(act); settled(false) }))
        #endif
    }
}

extension NodeView {
    /// The field's or text area's selection replaced with `text`, as its
    /// editor's paste would, so its `input` follows.
    func insertAtFieldSelection(_ text: String) {
        #if os(macOS)
        guard let editor = textArea ?? field?.currentEditor() as? NSTextView else { return }
        editor.insertText(text, replacementRange: editor.selectedRange())
        #else
        guard let editor: UITextInput = textArea ?? field, let range = editor.selectedTextRange else { return }
        if let fields = presenter?.fieldSelections {
            fields.nativeEdit(self, replacement: text, marked: editor.markedTextRange != nil) { editor.replace(range, withText: text) }
        } else { editor.replace(range, withText: text) }
        #endif
    }
}

#if EXACT_AGENT
extension Agent {
    /// `type <id> copy|cut|paste [text]` (spreadsheet F6): the event ⌘C, ⌘X
    /// or ⌘V delivers with the focus at `v` — a paste carrying `text` as
    /// the pasteboard's, which the driver leaves alone.
    func clipboardType(_ v: NodeView, _ edit: String, _ text: String?, board: Pasteboard? = nil) -> [String: Any] {
        let actions = ["copy": #selector(NodeView.copy(_:)), "cut": #selector(NodeView.cut(_:)), "paste": #selector(NodeView.paste(_:))]
        guard let action = actions[edit] else { return ["error": "type: \(edit) is not copy, cut or paste"] }
        let editing = v.field != nil || v.textArea != nil
        guard editing || v.clipboardTarget(action) != nil else { return ["error": "no \(edit) handler at view \(v.id) or above it"] }
        #if os(macOS)
        if editing {
            if let f = v.textArea, v.window?.firstResponder !== f { v.window?.makeFirstResponder(f) }
            if let f = v.field, f.currentEditor() == nil { v.window?.makeFirstResponder(f) }
        } else if v.acceptsFirstResponder, v.window?.firstResponder !== v { v.window?.makeFirstResponder(v) }
        #else
        let focus: UIView = v.textArea ?? v.field ?? v
        if focus.canBecomeFirstResponder, !focus.isFirstResponder { _ = focus.becomeFirstResponder() }
        #endif
        // A paste is ⌘V first. A `key` handler that preventDefault()s that
        // chord keeps the clipboard event from landing (drums: the driver's
        // paste skipped the key and hid that bug). Copy and cut stay the event.
        // The page's shortcuts hear the chord before the handlers, as the
        // web's capture listener does: a button declaring Meta+V takes it.
        // Its release comes up through the `keyup` handlers last, whatever
        // took the down, as the web driver's.
        // Command's own keyup after it, without its own bit, as a keyboard's.
        defer { if edit == "paste" { v.presenter?.keyUp(at: v, "v", held: "Meta+", code: "KeyV"); v.presenter?.keyUp(at: v, "Meta", held: "", code: "MetaLeft") } }
        if edit == "paste", let presenter = v.presenter {
            // Command's own keydown first, as a keyboard's (Charlie, 2026-10-07).
            _ = presenter.keyDown(at: v, "Meta", held: "Meta+", code: "MetaLeft")
            if pasteShortcut(v, presenter) {
                return ["typed": Int(v.id), "clipboard": edit, "shortcut": true, "delivery": "recognized"]
            }
            if presenter.keyDown(at: v, "v", held: "Meta+", code: "KeyV") {
                return ["typed": Int(v.id), "clipboard": edit, "delivery": "recognized"]
            }
        }
        if editing {
            // An unprevented paste inserts the driver's text, without the
            // pasteboard; a copy or cut is the event alone, as the web
            // driver's (agent-keys.mjs `deliverClipboard`).
            if !v.fieldClipboard(action, text: text ?? "", board: board), edit == "paste" {
                v.presenter?.fieldSelections.withIntent(v, "insertFromPaste") { v.insertAtFieldSelection(text ?? "") }
            }
            return ["typed": Int(v.id), "clipboard": edit, "delivery": "recognized", "value": Agent.shownValue(v.fieldText, of: v)]
        }
        v.clipboard(action, text: text ?? "", board: board)
        return ["typed": Int(v.id), "clipboard": edit, "delivery": "recognized"]
    }

    /// ⌘V at `v` through the shortcuts (`ShortcutsMac`, `ShortcutsIOS`):
    /// whether a button declaring it was pressed.
    private func pasteShortcut(_ v: NodeView, _ presenter: Presenter) -> Bool {
        #if os(macOS)
        // kVK_ANSI_V is 9.
        guard let window = v.window, let down = NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: .command,
            timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber, context: nil,
            characters: "v", charactersIgnoringModifiers: "v", isARepeat: false, keyCode: 9) else { return false }
        return presenter.shortcuts.perform(down)
        #elseif os(iOS)
        guard let node = presenter.shortcut(key: "v", held: "Meta+", focus: v) else { return false }
        presenter.press(node.id)
        return true
        #else
        return false
        #endif
    }
}
#endif
