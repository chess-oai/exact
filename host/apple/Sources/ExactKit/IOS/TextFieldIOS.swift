// Single-line UIKit text field for Contract `input`, split from TextAreaIOS.swift
// to keep every source file under the repository's 1,500-line cap.
#if os(iOS) || os(tvOS)
import UIKit

final class TextField: UITextField {
    /// Where the surface draws it, inside a placed canvas child (PlacedAccessibilityIOS.swift).
    override var accessibilityFrame: CGRect {
        get { placedAccessibilityFrame ?? super.accessibilityFrame }
        set { super.accessibilityFrame = newValue }
    }
    override var accessibilityActivationPoint: CGPoint {
        get { placedActivationPoint(from: super.accessibilityActivationPoint) ?? super.accessibilityActivationPoint }
        set { super.accessibilityActivationPoint = newValue }
    }
    weak var owner: NodeView?
    #if os(iOS)
    override var accessibilityDropPointDescriptors: [UIAccessibilityLocationDescriptor]? {
        get { owner.flatMap { $0.presenter?.dragIn?.dropPoints(of: $0) } ?? super.accessibilityDropPointDescriptors }
        set { super.accessibilityDropPointDescriptors = newValue }
    }
    #endif
    // A commit that changes no text sends no editing change: a `direction`
    // that came while it was marked applies here (LLP 1001 §1).
    override func unmarkText() {
        super.unmarkText()
        if markedTextRange == nil { owner?.finishCompositionIfEnded(text: text ?? "") }
        owner?.applyFieldDirection()
        owner?.applyFieldDecoration()
    }
    override func resignFirstResponder() -> Bool {
        let wasFirst = isFirstResponder
        let resigned = super.resignFirstResponder()
        if resigned, wasFirst {
            // Keep any live touch hold registered across focus changes;
            // it ends on touch/gesture completion, cancellation, or detach.
            ResignTrace.resigned(self, node: owner?.id)
        }
        return resigned
    }
    override func didMoveToWindow() {
        super.didMoveToWindow()
        if window == nil {
            pressHold?.cancel()
            #if os(iOS)
            owner?.presenter?.editorDetached(self)
            #endif
            ResignTrace.detached(self, node: owner?.id)
        }
    }
    private var pressHold: TouchPressHold?
    deinit { pressHold?.cancel() }
    func earlyPressBegan(_ touch: UITouch) {
        let hold = pressHold ?? TouchPressHold(fields: owner?.presenter?.fieldSelections, scope: self)
        pressHold = hold
        hold.earlyBegan(touch, fields: owner?.presenter?.fieldSelections, scope: self)
    }
    func earlyPressEnded(_ touch: UITouch) {
        pressHold?.earlyEnded(touch)
    }
    override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent?) {
        let hold = pressHold ?? TouchPressHold(fields: owner?.presenter?.fieldSelections, scope: self)
        pressHold = hold
        hold.viewBegan(touches, fields: owner?.presenter?.fieldSelections, scope: self)
        super.touchesBegan(touches, with: event)
    }
    override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent?) {
        super.touchesEnded(touches, with: event)
        pressHold?.viewEnded(touches, event: event)
    }
    override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent?) {
        super.touchesCancelled(touches, with: event)
        pressHold?.viewEnded(touches, event: event)
    }
    /// The hardware key whose handlers ran in `pressesBegan`: UIKit's own
    /// Backspace or Return for it does not run them again.
    var heard: String?
    override func textRect(forBounds bounds: CGRect) -> CGRect { owner?.nativeEditorRect(in: bounds) ?? super.textRect(forBounds: bounds) }
    override func editingRect(forBounds bounds: CGRect) -> CGRect { owner?.nativeEditorRect(in: bounds) ?? super.editingRect(forBounds: bounds) }
    override func placeholderRect(forBounds bounds: CGRect) -> CGRect { owner?.nativeEditorRect(in: bounds) ?? super.placeholderRect(forBounds: bounds) }
    override func layoutSubviews() {
        super.layoutSubviews()
        showFieldLines()
    }
    #if !os(tvOS)
    /// A search field's clear button sits where `UISearchTextField`'s does.
    override func clearButtonRect(forBounds bounds: CGRect) -> CGRect { owner?.searchChrome?.clearButtonRect(forBounds: bounds) ?? super.clearButtonRect(forBounds: bounds) }
    #endif
    override func pressesBegan(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        let remaining=owner?.pressedControls(presses,down:true) ?? presses
        if remaining.isEmpty { return }
        if owner?.editorKeyDown(remaining) == true { return }
        heard = remaining.first?.key.map(NodeView.keyName)
        super.pressesBegan(remaining,with:event)
    }
    override func pressesEnded(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        heard = nil
        let remaining=owner?.pressedControls(presses,down:false) ?? presses
        if !remaining.isEmpty {owner?.editorKeyUp(remaining); super.pressesEnded(remaining,with:event)}
    }
    override func pressesCancelled(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        heard = nil
        let remaining=owner?.pressedControls(presses,down:false) ?? presses
        if !remaining.isEmpty {super.pressesCancelled(remaining,with:event)}
    }
    override var textInputMode: UITextInputMode? {
        if owner?.props["emojiPicker"] == "true",
           let emoji = UITextInputMode.activeInputModes.first(where: { $0.primaryLanguage == "emoji" }) {
            return emoji
        }
        return super.textInputMode
    }
    /// UIKit puts the caret at the end as a field takes the focus, which is
    /// no selection of the person's; one a script set while it had no focus
    /// is shown instead (x2apps codeedit #2).
    override func becomeFirstResponder() -> Bool {
        if owner?.keepsFocus(from: self) == true { return false } // a prevented pointerdown's touch (LLP 1005 §3)
        #if !os(tvOS)
        owner?.presenter?.session?.view?.installKeyboardProbe()
        #endif
        let selections = owner?.presenter?.fieldSelections
        let ok = selections?.quietly { super.becomeFirstResponder() } ?? super.becomeFirstResponder()
        if ok, let owner { selections?.focused(owner) }
        return ok
    }
    override func setMarkedText(_ markedText: String?, selectedRange: NSRange) {
        owner?.presenter?.supersedePress() // composed text, as typed text
        owner?.presenter?.heldKey(at: owner) // a key on a held node lets its hold go (HeldState.swift)
        let marked = markedText ?? ""
        if markedTextRange == nil, marked.isEmpty, selectedTextRange?.isEmpty != false {
            owner?.finishCompositionIfEnded(text: text ?? "")
            return
        }
        if markedTextRange == nil, !marked.isEmpty {
            guard owner?.presenter?.fieldSelections.beginComposition(owner) ?? true else { return }
        }
        if let selections = owner?.presenter?.fieldSelections {
            selections.nativeEdit(owner, replacement: marked, marked: markedTextRange != nil || !marked.isEmpty) { super.setMarkedText(markedText, selectedRange: selectedRange) }
        } else { super.setMarkedText(markedText, selectedRange: selectedRange) }
        if markedTextRange == nil { owner?.finishCompositionIfEnded(text: text ?? "") }
    }
    override func insertText(_ text: String) {
        owner?.presenter?.supersedePress() // typed text, as a key (PressHandoffIOS)
        owner?.presenter?.heldKey(at: owner) // a key on a held node lets its hold go (HeldState.swift)
        if let selections = owner?.presenter?.fieldSelections {
            selections.nativeEdit(owner, replacement: text, marked: markedTextRange != nil) { super.insertText(text) }
        } else { super.insertText(text) }
        if markedTextRange == nil { owner?.finishCompositionIfEnded(text: self.text ?? "") }
    }
    override func deleteBackward() {
        owner?.presenter?.supersedePress()
        owner?.presenter?.heldKey(at: owner) // a key on a held node lets its hold go (HeldState.swift)
        if heard != "Backspace", let owner, !owner.disabled, owner.presenter?.keyDown(at: owner, "Backspace") == true { return }
        if let selections = owner?.presenter?.fieldSelections {
            selections.nativeEdit(owner, replacement: "", marked: markedTextRange != nil) { super.deleteBackward() }
        } else { super.deleteBackward() }
        if markedTextRange == nil { owner?.finishCompositionIfEnded(text: text ?? "") }
    }
    // DOM's clipboard events, before the field's own (Clipboard.swift).
    override func copy(_ sender: Any?) { NodeView.fieldEdit(owner, #selector(NodeView.copy(_:))) { super.copy(sender) } }
    override func cut(_ sender: Any?) { NodeView.fieldEdit(owner, #selector(NodeView.cut(_:))) { super.cut(sender) } }
    #if os(iOS)
    /// The pasteboard `canPerformAction` and `paste` inspect; nil uses `UIPasteboard.general`.
    var pasteboard: UIPasteboard?
    private var forwardingPaste = false
    override func paste(_ sender: Any?) { performPaste(#selector(paste(_:)), sender: sender) }
    override func pasteAndMatchStyle(_ sender: Any?) { performPaste(#selector(pasteAndMatchStyle(_:)), sender: sender) }
    override func canPerformAction(_ action: Selector, withSender sender: Any?) -> Bool {
        if let owner, owner.fieldIsEditable {
            if owner.pastesFiles(action, on: pasteboard) { return true }
        } else if isEnabled, owner?.pastesDeclaredAttachment(action, on: pasteboard) == true {
            return false
        }
        return super.canPerformAction(action, withSender: sender)
    }
    private func performPaste(_ action: Selector, sender: Any?) {
        // Drop re-entry from an embedder target that redirects the forwarded attachment back to this field.
        guard !forwardingPaste else { return }
        if let owner, !owner.fieldIsEditable, owner.clipboardHearer(#selector(NodeView.paste(_:))) != nil {
            let board = pasteboard ?? .general
            // `canPerformAction` cannot separate `UIPasteboard.urls = [file]` from a web link
            // without reading values. Decide at the paste itself, forwarding any attachment up
            // the responder chain as declining `canPerformAction` would have.
            let claim = NodeView.pasteClaim(board)
            if !claim.urls.isEmpty || claim.png != nil {
                if let target = next?.target(forAction: action, withSender: sender), (target as AnyObject) !== self {
                    forwardingPaste = true
                    defer { forwardingPaste = false }
                    UIApplication.shared.sendAction(action, to: target, from: sender, for: nil)
                }
                return
            }
            NodeView.fieldEdit(owner, #selector(NodeView.paste(_:)), board: board, files: []) {
                if super.canPerformAction(#selector(paste(_:)), withSender: sender) { super.paste(sender) }
            }
            return
        }
        NodeView.fieldEdit(owner, #selector(NodeView.paste(_:)), board: pasteboard) {
            if super.canPerformAction(#selector(paste(_:)), withSender: sender) { super.paste(sender) }
        }
    }
    #else
    override func paste(_ sender: Any?) {
        NodeView.fieldEdit(owner, #selector(NodeView.paste(_:))) {
            if super.canPerformAction(#selector(paste(_:)), withSender: sender) { super.paste(sender) }
        }
    }
    #endif
}

extension NodeView {
    /// The node's `direction` as the base of every paragraph of a plain
    /// field's text and what is typed next, at its side (LLP 1001 §1), again
    /// after what can bring back another's: an undo, a composition's end. A
    /// Markdown editor says its own lines' (LLP 1045 D11). Attributes only.
    func applyBaseDirection(to tv: UITextView) {
        guard (tv as? TextArea)?.markup == nil, tv.markedTextRange == nil else { return }
        let direction = fieldBaseDirection, alignment = tv.textAlignment, storage = tv.textStorage
        let directed = { (style: NSParagraphStyle?) -> NSParagraphStyle? in
            guard style?.baseWritingDirection != direction || style?.alignment != alignment else { return nil }
            let next = style?.mutableCopy() as? NSMutableParagraphStyle ?? NSMutableParagraphStyle()
            next.baseWritingDirection = direction
            next.alignment = alignment
            return next
        }
        storage.beginEditing()
        storage.enumerateAttribute(.paragraphStyle, in: NSRange(location: 0, length: storage.length)) { value, range, _ in
            if let next = directed(value as? NSParagraphStyle) { storage.addAttribute(.paragraphStyle, value: next, range: range) }
        }
        storage.endEditing()
        if let next = directed(tv.typingAttributes[.paragraphStyle] as? NSParagraphStyle) { tv.typingAttributes[.paragraphStyle] = next }
    }
    package func textViewDidChangeSelection(_ textView: UITextView) {
        // A person's selection beside a hidden link destination (LLP 1045 D5).
        if let f = textView as? TextArea, let editor = f.markup {
            guard !editor.applying, !editor.styling, f.markedTextRange == nil else { return }
            let live = f.selectedRange
            let edited = f.changingText || f.placingCaret || f.markupLength != f.textStorage.length
            let keyDriven = !f.handlingTouchEvent && f.hasActiveKeyPress
            let pointerPress = editor.pressing && !f.settingScriptSelection && !keyDriven
            if !edited, editor.pressing {
                if keyDriven {
                    f.keyMovedDuringPress = true
                    f.scriptedDuringPress = nil
                } else if pointerPress {
                    f.keyMovedDuringPress = false
                    let keepScripted = f.focusingPress && live.length == 0 && !f.hasActivePressGesture
                        && (f.becomingFirstResponder || !f.focusingTapPlacedCaret)
                    if keepScripted {
                        if !f.becomingFirstResponder { f.focusingTapPlacedCaret = true }
                    } else {
                        f.scriptedDuringPress = nil
                    }
                }
            }
            let placed = edited ? live : editor.place(live, from: f.markupSelection, in: f.textStorage, press: pointerPress)
            f.markupSelection = placed
            f.markupLength = f.textStorage.length
            if placed != live {
                f.placingCaret = true
                f.selectedRange = placed
                f.placingCaret = false
            }
            presenter?.fieldSelections.changed(self)
            if f.isFirstResponder { editor.bookmark = f.selectedRange }
            if !editor.pressing { restyleMarkup(selectionMoved: true) }
            publishMarkupSelection()
            return
        }
        if textView.markedTextRange == nil { finishSilentUnmark(text: textView.text ?? "") }
        presenter?.fieldSelections.changed(self) // a plain textarea's `select` (x2apps codeedit #2)
    }
    package func textViewDidBeginEditing(_ textView: UITextView) {
        presenter?.collections.pinsChanged()
        presenter?.editing = self
        presenter?.fieldSelections.focused(self)
        presenter?.focus(id)
        lookState(focus: true)
        updateFocusRing()
        if let p = presenter, !p.preventingFocusScroll { p.reveal(self) }
        publishMarkupSelection(force: true)
    }
    package func textViewDidEndEditing(_ textView: UITextView) { presenter?.collections.pinsChanged();
        if presenter?.editing === self { presenter?.editing = nil }
        presenter?.fieldSelections.endCompositionBeforeBlur(self, value: textView.text ?? "")
        presenter?.commitEdit(id, textView.text ?? "", change: handlers.contains("change"), endingEditing: true)
        presenter?.blur(id)
        lookState(focus: false)
        updateFocusRing()
        if let p = presenter {
            DispatchQueue.main.async { [weak p] in
                p?.reconcileWriterHeldPinnedRoom()
            }
        }
    }
}
#endif
