// Contract textarea: UITextView keeps Enter as a newline, never a submission.
#if os(iOS) || os(tvOS)
import UIKit

// The software keyboard calls UIKeyInput directly, including deletion in an
// empty field: its Backspace and Return are keys the `key` handlers hear
// too. A hardware keyboard's keys reach them in `pressesBegan`, before UIKit
// edits with them (KeyEvents.swift).
/// Under the agent, the last things that took the focus from Exact's native
/// editors or took an editor out of its window, so a test can tell UIKit's
/// resignation of a focused editor from Exact's, and the same editor from a
/// remounted one (`state`'s `focus.events` and `focus.native`). Each event has
/// a number, a kind (`resign` or `detach`), the node and the editor's token,
/// one per native editor and never reused in the process; a resignation says
/// who called it: `uikit-keyboards` when UIKit's keyboard machinery did with
/// no Exact frame between (as when the scene moves to the other display of an
/// iPhone Duo), else `other`.
enum ResignTrace {
    nonisolated(unsafe) static var events: [[String: Any]] = []
    nonisolated(unsafe) private static var seq = 0
    nonisolated(unsafe) private static var tokens = 0
    nonisolated(unsafe) private static var tokenKey: UInt8 = 0
    /// A native editor's token, given on first use.
    static func token(_ view: UIView) -> Int {
        if let token = objc_getAssociatedObject(view, &tokenKey) as? Int { return token }
        tokens += 1
        objc_setAssociatedObject(view, &tokenKey, tokens, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
        return tokens
    }
    static func resigned(_ view: UIView, node: UInt32?) {
        #if EXACT_INSPECT
        guard ExactEnv.agentMode else { return }
        // UIKit's keyboard machinery, and no frame of the app between it and the
        // editor's `resignFirstResponder` (this function and that override are
        // below the override's frames): a private name, read in a development
        // build only (LLP 1035.003)
        let frames = Thread.callStackSymbols
        let app = Bundle.main.executableURL?.lastPathComponent ?? "ExactKit"
        let uikit: Bool = {
            guard let k = frames.firstIndex(where: { $0.contains("_UIRemoteKeyboards") }),
                  let j = frames[..<k].lastIndex(where: { $0.contains("resignFirstResponder") }) else { return false }
            return !frames[(j + 1)..<k].contains { $0.contains(app) || $0.contains("ExactKit") }
        }()
        note(["kind": "resign", "node": node.map { Int($0) } ?? NSNull(), "token": token(view), "by": uikit ? "uikit-keyboards" : "other"])
        #endif
    }
    static func detached(_ view: UIView, node: UInt32?) {
        guard ExactEnv.agentMode else { return }
        note(["kind": "detach", "node": node.map { Int($0) } ?? NSNull(), "token": token(view)])
    }
    private static func note(_ event: [String: Any]) {
        seq += 1
        events.append(event.merging(["seq": seq]) { a, _ in a })
        if events.count > 16 { events.removeFirst(events.count - 16) }
    }
}

/// Reference box so `UITextView(usingTextLayoutManager:)` leaves zeroed `nil` state.
final class ScriptedPressSelection {
    let selection: FieldSelection
    init(_ selection: FieldSelection) { self.selection = selection }
}

package final class TextArea: UITextView {
    /// Where the surface draws it, inside a placed canvas child (PlacedAccessibilityIOS.swift).
    package override var accessibilityFrame: CGRect {
        get { placedAccessibilityFrame ?? super.accessibilityFrame }
        set { super.accessibilityFrame = newValue }
    }
    package override var accessibilityActivationPoint: CGPoint {
        get { placedActivationPoint(from: super.accessibilityActivationPoint) ?? super.accessibilityActivationPoint }
        set { super.accessibilityActivationPoint = newValue }
    }
    // UIKit already owns a specialized manager per editor. Its native text
    // undo actions require that manager; observe it without replacing it.
    private var textUndo: NativeTextUndo?
    package override var undoManager: UndoManager? {
        guard let manager = super.undoManager else { return nil }
        if textUndo?.manager !== manager {
            textUndo = NativeTextUndo(manager: manager, before: { [weak self] in
                self?.markup?.applying = true
            }, after: { [weak self] in
                guard let self else { return }
                if let editor = markup {
                    editor.applying = false
                    editor.bookmark = selectedRange
                }
                owner?.textViewDidChange(self)
            })
        }
        return manager
    }

    weak var owner: NodeView?
    #if os(iOS)
    package override var accessibilityDropPointDescriptors: [UIAccessibilityLocationDescriptor]? {
        get { owner.flatMap { $0.presenter?.dragIn?.dropPoints(of: $0) } ?? super.accessibilityDropPointDescriptors }
        set { super.accessibilityDropPointDescriptors = newValue }
    }
    #endif
    /// Whether the text fits its box, as a browser's textarea scrolls only
    /// text that overflows: its laid-out height and vertical inset, within
    /// half a device pixel of the box, which absorbs the arithmetic between
    /// the kernel's layout and TextKit's. UIKit's content size rounds up to a
    /// whole point (one line of 17-point text filling a 20.287-point field
    /// measures 21), so it cannot tell.
    var fits: Bool {
        // The usage reaches the empty line a trailing newline leaves for the
        // caret, as the kernel measures it (LLP 1008); so does TextKit 1's used
        // rect, after a fallback, once the glyphs are laid out (it lays out none)
        let text = textLayoutManager.map { $0.usageBoundsForTextContainer.height } ?? {
            layoutManager.ensureLayout(for: textContainer)
            return layoutManager.usedRect(for: textContainer).height
        }()
        return text + textContainerInset.top + textContainerInset.bottom <= bounds.height + 0.5 / max(1, traitCollection.displayScale)
    }
    /// A person drags only text that overflows: UIKit would scroll a fitting
    /// field by the fraction its content size rounds up, and the drag would
    /// be the field's and no ancestor's
    package override func gestureRecognizerShouldBegin(_ gesture: UIGestureRecognizer) -> Bool {
        if gesture === panGestureRecognizer, fits { return false }
        return super.gestureRecognizerShouldBegin(gesture)
    }
    /// The hardware key whose handlers ran in `pressesBegan`: UIKit's own
    /// newline or deletion for it does not run them again (`TextField.heard`).
    var heard: String?
    /// The software keyboard's Return or Backspace reaches `insertText` and
    /// `deleteBackward` with no key event: its handlers hear it here. True
    /// when one prevented it, and the edit is skipped.
    private func softwareKeyPrevented(_ name: String) -> Bool {
        guard heard != name, let owner, !owner.disabled else { return false }
        return owner.presenter?.keyDown(at: owner, name) == true
    }
    /// The Markdown styler when `markup="markdown"` (LLP 1045 D5).
    package var markup: MarkdownEditing? {
        didSet { (textContainer as? TextAreaContainer)?.markup = markup }
    }
    /// A plain textarea's painted decorations (LLP 1114.007).
    var decorations: FieldDecorations?
    /// An edit is under way: the selection it moves is the edit's, not the
    /// person's, and stays where the edit puts it (`MarkupHidden.swift`).
    var changingText = false
    /// The host is moving the caret across a hidden link destination.
    var placingCaret = false
    /// A selection the app sets is going in (`NodeView.showSelection`): it
    /// is no press's, whatever `pressing` says.
    var settingScriptSelection = false
    /// The accepted selection (range and direction) the app set during the
    /// press (a select on focus): the press's end keeps or restores it after
    /// UIKit places the focusing tap's caret.
    var scriptedDuringPress: ScriptedPressSelection?
    /// Whether the press in progress gave this field focus: UIKit's collapsed
    /// tap caret placement during a focusing press must not clear `scriptedDuringPress`.
    var focusingPress = false
    /// Whether `super.becomeFirstResponder()` is running: UIKit may adjust the
    /// selection before the tap gesture places the caret.
    var becomingFirstResponder = false
    /// Whether UIKit has already placed the single collapsed tap caret of a
    /// focusing press outside `becomeFirstResponder`. A subsequent collapsed
    /// caret move (e.g., a loupe drag) clears `scriptedDuringPress`.
    var focusingTapPlacedCaret = false
    /// Whether `touchesBegan` ran on this text view for the current press (false
    /// when only `PointerRecognizer` saw the touch, or once typing ended placement).
    var pressReachedView = false
    /// Whether a touch/press contact is active on this field (Markdown or plain).
    private var touchPressing = false
    /// Whether the press has held a `UITouch`: only then can its touches end
    /// unseen. A press begun with no touch lasts until it is told it ended.
    private var pressSawTouch = false
    /// The window where this field's active press began, kept weakly so a
    /// press that detaches the field still flushes its window.
    private weak var pressWindow: UIWindow?
    var activePressWindow: UIWindow? { pressWindow ?? window }
    /// The window this field's deferred blur waits on.
    private(set) weak var deferredBlurWindow: UIWindow?
    /// Non-modifier hardware keys currently held down on this field.
    /// Optional so `UITextView(usingTextLayoutManager:)` leaves zeroed `nil` state.
    private var activeKeyPresses: NSHashTable<UIPress>?
    /// A hardware key handler (`pressesBegan`/`pressesChanged`) is running.
    var handlingKeyPress = false
    /// A touch handler (`touchesBegan`/`Moved`/`Ended`/`Cancelled`) is running.
    var handlingTouchEvent = false
    /// The most recent selection move during the active touch came from a
    /// hardware key rather than touch placement: release preserves it.
    var keyMovedDuringPress = false
    var hasActiveKeyPress: Bool {
        if handlingKeyPress { return true }
        guard let table = activeKeyPresses else { return false }
        for press in table.allObjects {
            if press.phase == .ended || press.phase == .cancelled {
                table.remove(press)
                continue
            }
            return true
        }
        return false
    }
    private static func isModifierKey(_ code: UIKeyboardHIDUsage) -> Bool {
        switch code {
        case .keyboardLeftControl, .keyboardLeftShift, .keyboardLeftAlt, .keyboardLeftGUI,
             .keyboardRightControl, .keyboardRightShift, .keyboardRightAlt, .keyboardRightGUI,
             .keyboardCapsLock, .keyboardLockingCapsLock:
            return true
        default:
            return false
        }
    }
    /// Whether a press-end completion is queued on the main queue: a new tap
    /// arriving before it runs supersedes the prior press rather than joining it.
    private var pressEndPending = false
    /// Blur restyle/reflow is held while an active press runs.
    private var deferredBlur = false
    /// An input method is marking text: its edit stays the platform's.
    var markingText = false
    /// The Markdown editor's selection as last seen, which a person's next
    /// change is placed from, and the source's length then: a change that
    /// comes with a new length is an edit's.
    var markupSelection: NSRange?
    var markupLength = 0
    /// Its inline atoms' and task checkboxes' accessibility elements, and the tap that presses them (FieldAtoms.swift).
    var atomElements: [AtomElement] = []
    var taskElements: [TaskElement] = []
    var atomTap: (AnyObject, UITapGestureRecognizer)?
    /// Where the atom under the pointer starts, and the hover that finds it, while a kind has `:hover` paint.
    package var hoveredAtom: Int?
    var atomHover: (AnyObject, UIGestureRecognizer)?
    // Typed text never takes a link's, atom's or task's marks from the character before the caret.
    package override var typingAttributes: [NSAttributedString.Key: Any] {
        get { super.typingAttributes }
        set { var shown = newValue; shown[.markupHidden] = nil; shown[.markupOpener] = nil; shown[.markupAtom] = nil; shown[.markupTask] = nil; super.typingAttributes = shown }
    }
    // VoiceOver reads the text without hidden link destinations (LLP 1045 D1).
    package override var accessibilityValue: String? {
        get { markup != nil ? textStorage.shownText(in: NSRange(location: 0, length: textStorage.length)) : super.accessibilityValue }
        set { super.accessibilityValue = newValue }
    }
    /// A caret at a hidden link destination's edge steps, or deletes, from
    /// its other edge, so the step is over visible text (LLP 1045 D5).
    func crossHidden(backward: Bool) {
        guard let markup, markedTextRange == nil, selectedRange.length == 0,
              let from = markup.crossing(selectedRange.location, backward: backward, in: textStorage) else { return }
        placingCaret = true
        defer { placingCaret = false }
        let place = { self.selectedRange = NSRange(location: from, length: 0); self.markupSelection = self.selectedRange; self.markupLength = self.textStorage.length }
        if let fields = owner?.presenter?.fieldSelections { fields.quietly(place) } else { place() }
    }

    package override func setMarkedText(_ markedText: String?, selectedRange: NSRange) {
        owner?.presenter?.supersedePress() // composed text, as typed text
        owner?.presenter?.heldKey(at: owner) // a key on a held node lets its hold go (HeldState.swift)
        let marked = markedText ?? ""
        if markedTextRange == nil, marked.isEmpty, self.selectedRange.length == 0 {
            owner?.finishCompositionIfEnded(text: text ?? "")
            return
        }
        if markedTextRange == nil, !marked.isEmpty {
            guard owner?.presenter?.fieldSelections.beginComposition(owner) ?? true else { return }
        }
        // A composition that starts over a selection holding hidden source
        // first deletes what the selection shows, as the editor deletes it,
        // and then composes at the resulting caret; over kept source alone
        // it composes where text typed there lands (`MarkdownEditing.rewrite`).
        // The deletion's `input` callback may move the selection over more
        // hidden source, so the live selection is revalidated before
        // `super.setMarkedText`.
        if takesEdits, markup != nil, markedTextRange == nil, let owner {
            let marked = markedText ?? ""
            let fields = owner.presenter?.fieldSelections
            let allowsLimit = { (removed: Int) in
                assert(removed <= self.textStorage.length)
                return fields?.replacing.contains(owner.id) == true
                    || TextInputLimit.allows(length: self.textStorage.length - removed, replacing: 0, with: marked.utf16.count, props: owner.props)
            }
            var revalidated = false
            var completed = false
            for _ in 0..<8 {
                let range = self.selectedRange
                guard takesEdits, owner.textArea === self, markedTextRange == nil,
                      range.location != NSNotFound, NSMaxRange(range) <= textStorage.length else {
                    fields?.inputDetails[owner.id] = nil
                    return
                }
                guard let active = self.markup else {
                    if revalidated, !allowsLimit(range.length) { fields?.inputDetails[owner.id] = nil; return }
                    completed = true
                    break
                }
                guard !active.applying else {
                    if revalidated { fields?.inputDetails[owner.id] = nil; return }
                    completed = true
                    break
                }
                if !revalidated, range.length == 0 { completed = true; break }
                guard let rewrite = active.rewrite(range, with: marked, selection: range, intent: .replace, in: textStorage) else {
                    if revalidated, !allowsLimit(range.length) { fields?.inputDetails[owner.id] = nil; return }
                    completed = true
                    break
                }
                let before = textStorage.string
                let removed = rewrite.edits.reduce(0) { $0 + $1.range.length }
                guard allowsLimit(removed) else { fields?.inputDetails[owner.id] = nil; return }
                if rewrite.edits.contains(where: { $0.range.length > 0 }) {
                    // The app hears the deletion as its own input first.
                    let heard = fields.map { fields in fields.withIntent(owner, "deleteByComposition") {
                        fields.shouldEdit(owner, range: range, replacement: "", marked: false)
                    } } ?? true
                    guard heard else { return }
                    // `beforeinput` may have changed `maxlength`, editability, markup mode, selection, or source UTF-16
                    // units: the edit is worked out again from the live field.
                    let liveRange = self.selectedRange
                    guard takesEdits, owner.textArea === self, markedTextRange == nil,
                          textStorage.string.utf16.elementsEqual(before.utf16),
                          liveRange.location != NSNotFound, NSMaxRange(liveRange) <= textStorage.length else {
                        fields?.inputDetails[owner.id] = nil
                        return
                    }
                    var liveRewrite: MarkupRewrite?
                    if let active = self.markup {
                        guard !active.applying else { fields?.inputDetails[owner.id] = nil; return }
                        liveRewrite = active.rewrite(liveRange, with: marked, selection: liveRange, intent: .replace, in: textStorage)
                    }
                    if let liveRewrite, let active = self.markup {
                        let liveRemoved = liveRewrite.edits.reduce(0) { $0 + $1.range.length }
                        guard allowsLimit(liveRemoved) else { fields?.inputDetails[owner.id] = nil; return }
                        if liveRewrite.edits.contains(where: { $0.range.length > 0 }) {
                            let deletion = MarkupRewrite(edits: liveRewrite.edits.map { ($0.range, "") }, caret: liveRewrite.edits.first?.range.location)
                            owner.applyMarkup(deletion, in: self, active)
                            revalidated = true
                            continue
                        } else if let place = liveRewrite.edits.first?.range.location {
                            fields?.inputDetails[owner.id] = nil
                            placingCaret = true
                            self.selectedRange = NSRange(location: place, length: 0)
                            markupSelection = self.selectedRange
                            markupLength = textStorage.length
                            placingCaret = false
                            revalidated = true
                            continue
                        } else {
                            fields?.inputDetails[owner.id] = nil
                            return
                        }
                    } else {
                        // Markdown turned off, or no hidden source left under the live
                        // selection: the composition replaces it natively.
                        fields?.inputDetails[owner.id] = nil
                        guard allowsLimit(liveRange.length) else { return }
                        completed = true
                        break
                    }
                } else if let place = rewrite.edits.first?.range.location {
                    placingCaret = true
                    self.selectedRange = NSRange(location: place, length: 0)
                    markupSelection = self.selectedRange
                    markupLength = textStorage.length
                    placingCaret = false
                    revalidated = true
                    continue
                } else {
                    // Empty marked text over kept source alone changes nothing.
                    fields?.inputDetails[owner.id] = nil
                    return
                }
            }
            if !completed { fields?.inputDetails[owner.id] = nil; return }
        }
        markingText = true
        defer { markingText = false }
        if let selections = owner?.presenter?.fieldSelections {
            selections.nativeEdit(owner, replacement: marked, marked: markedTextRange != nil || !marked.isEmpty) { super.setMarkedText(markedText, selectedRange: selectedRange) }
        } else { super.setMarkedText(markedText, selectedRange: selectedRange) }
        if markedTextRange == nil { owner?.finishCompositionIfEnded(text: text ?? "") }
    }
    // A commit that changes no text posts no change: paint held back while
    // it was marked catches up here, and a `direction` that came meanwhile.
    package override func unmarkText() {
        super.unmarkText()
        if markedTextRange == nil { owner?.finishCompositionIfEnded(text: text ?? "") }
        owner?.restyleMarkup()
        owner?.restyleDecorations()
        owner?.applyBaseDirection(to: self)
        owner?.applyTextAreaDecoration()
    }
    package override func insertText(_ text: String) {
        owner?.presenter?.supersedePress() // typed text, as a key (PressHandoffIOS)
        owner?.presenter?.heldKey(at: owner) // a key on a held node lets its hold go (HeldState.swift)
        if text == "\n", markedTextRange == nil, softwareKeyPrevented("Enter") { return }
        // UIKeyInput (including the software keyboard) need not ask the
        // text-view delegate before insertion. Handle a plain Return here,
        // the app's `beforeinput` first; the command's own native insertion
        // bypasses through `applying`.
        if text == "\n", takesEdits, let editor = markup, !editor.applying, markedTextRange == nil, let owner, owner.isMarkdown {
            let line = {
                if !owner.formatMarkup("newline", selection: self.selectedRange),
                   self.markup == nil, owner.textArea === self, self.takesEdits {
                    if owner.presenter?.fieldSelections.replacing.contains(owner.id) == true
                        || TextInputLimit.allows(self.text ?? "", range: self.selectedRange, replacement: text, props: owner.props) {
                        super.insertText(text)
                    } else {
                        owner.presenter?.fieldSelections.inputDetails[owner.id] = nil
                    }
                }
            }
            if let selections = owner.presenter?.fieldSelections {
                selections.nativeEdit(owner, replacement: text, marked: false, stands: { [weak self, weak owner] in owner?.textArea === self }, line)
            } else { line() }
            return
        }
        if performMarkupKeyInput(with: text, intent: .replace) { return }
        if let selections = owner?.presenter?.fieldSelections {
            selections.nativeEdit(owner, replacement: text, marked: markedTextRange != nil) { super.insertText(text) }
        } else { super.insertText(text) }
        if markedTextRange == nil { owner?.finishCompositionIfEnded(text: self.text ?? "") }
    }

    package override func deleteBackward() {
        owner?.presenter?.supersedePress()
        owner?.presenter?.heldKey(at: owner) // a key on a held node lets its hold go, a deletion that changes nothing included (HeldState.swift)
        if softwareKeyPrevented("Backspace") { return }
        crossHidden(backward: true)
        if performMarkupKeyInput(with: "", intent: .deleteBackward) { return }
        if let selections = owner?.presenter?.fieldSelections {
            selections.nativeEdit(owner, replacement: "", marked: markedTextRange != nil) { super.deleteBackward() }
        } else { super.deleteBackward() }
        if markedTextRange == nil { owner?.finishCompositionIfEnded(text: text ?? "") }
    }
    /// Directional deletion intent for a UIKit delegate replacement.
    func deleteIntent(for range: NSRange, replacement text: String) -> MarkupEditIntent {
        guard text.isEmpty, selectedRange.length == 0, range.length > 0 else { return .replace }
        if heard == "Delete", range.location == selectedRange.location { return .deleteForward }
        if NSMaxRange(range) == selectedRange.location { return .deleteBackward }
        return .replace
    }
    /// Handles Markdown `insertText`/`deleteBackward` (LLP 1045 D5), since
    /// UIKit's key input need not ask the delegate first. Checks `maxlength`
    /// before `beforeinput`, then recomputes the edit and limit from the live
    /// selection after `beforeinput` returns so selection moves take effect.
    private func performMarkupKeyInput(with text: String, intent: MarkupEditIntent) -> Bool {
        guard takesEdits, let markup, !markup.applying, markedTextRange == nil, let owner else { return false }
        let targetRange = { () -> NSRange in
            var range = self.selectedRange
            // A Backspace at a caret deletes the grapheme before it.
            if intent == .deleteBackward, text.isEmpty, range.length == 0, range.location > 0 {
                range = ((self.text ?? "") as NSString).rangeOfComposedCharacterSequence(at: range.location - 1)
            }
            return range
        }
        let replacing = { owner.presenter?.fieldSelections.replacing.contains(owner.id) == true }
        let initialRange = targetRange()
        if let initial = markup.rewrite(initialRange, with: text, selection: selectedRange, intent: intent, in: textStorage) {
            guard replacing() || TextInputLimit.allows(length: textStorage.length, rewrite: initial, props: owner.props) else { return true }
        } else {
            guard replacing() || TextInputLimit.allows(self.text ?? "", range: initialRange, replacement: text, props: owner.props) else { return true }
        }
        let before = textStorage.string
        let apply = {
            guard self.takesEdits, owner.textArea === self, self.markedTextRange == nil,
                  self.textStorage.string.utf16.elementsEqual(before.utf16) else {
                owner.presenter?.fieldSelections.inputDetails[owner.id] = nil
                return
            }
            if let active = self.markup {
                guard !active.applying else {
                    owner.presenter?.fieldSelections.inputDetails[owner.id] = nil
                    return
                }
                if intent == .deleteBackward, text.isEmpty { self.crossHidden(backward: true) }
                let liveRange = targetRange()
                if let rewrite = active.rewrite(liveRange, with: text, selection: self.selectedRange, intent: intent, in: self.textStorage) {
                    guard replacing() || TextInputLimit.allows(length: self.textStorage.length, rewrite: rewrite, props: owner.props) else {
                        owner.presenter?.fieldSelections.inputDetails[owner.id] = nil
                        return
                    }
                    owner.applyMarkup(rewrite, in: self, active)
                    return
                }
            }
            let liveRange = targetRange()
            guard replacing() || TextInputLimit.allows(self.text ?? "", range: liveRange, replacement: text, props: owner.props) else {
                owner.presenter?.fieldSelections.inputDetails[owner.id] = nil
                return
            }
            if intent == .deleteBackward, text.isEmpty {
                guard liveRange.length > 0 else {
                    owner.presenter?.fieldSelections.inputDetails[owner.id] = nil
                    return
                }
                self.changingText = true
                defer { self.changingText = false }
                super.deleteBackward()
            } else if !text.isEmpty || liveRange.length > 0 {
                self.changingText = true
                defer { self.changingText = false }
                super.insertText(text)
            } else {
                owner.presenter?.fieldSelections.inputDetails[owner.id] = nil
            }
        }
        if let selections = owner.presenter?.fieldSelections {
            selections.nativeEdit(owner, replacement: text, marked: false, stands: { [weak self, weak owner] in owner?.textArea === self }, apply)
        } else {
            apply()
        }
        return true
    }

    package override func pressesBegan(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        let remaining=owner?.pressedControls(presses,down:true) ?? presses
        if remaining.isEmpty || owner?.editorKeyDown(remaining) == true { return }
        heard = remaining.first?.key.map(NodeView.keyName)
        if let key = remaining.first?.key, key.modifierFlags.intersection([.shift, .command, .control]).isEmpty,
           key.keyCode == .keyboardLeftArrow || key.keyCode == .keyboardRightArrow {
            crossHidden(backward: key.keyCode == .keyboardLeftArrow)
        }
        let nonModifier = remaining.filter { press in press.key.map { !Self.isModifierKey($0.keyCode) } ?? false }
        if !nonModifier.isEmpty {
            if activeKeyPresses == nil { activeKeyPresses = .weakObjects() }
            for press in nonModifier { activeKeyPresses?.add(press) }
        }
        let wasKey = handlingKeyPress
        if !nonModifier.isEmpty { handlingKeyPress = true }
        defer { handlingKeyPress = wasKey }
        super.pressesBegan(remaining,with:event)
    }
    package override func pressesChanged(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        let hasNonModifier = presses.contains { press in press.key.map { !Self.isModifierKey($0.keyCode) } ?? false }
        let wasKey = handlingKeyPress
        if hasNonModifier { handlingKeyPress = true }
        defer { handlingKeyPress = wasKey }
        super.pressesChanged(presses, with: event)
    }
    package override func pressesEnded(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        heard = nil
        for press in presses { activeKeyPresses?.remove(press) }
        let remaining=owner?.pressedControls(presses,down:false) ?? presses
        if !remaining.isEmpty {owner?.editorKeyUp(remaining); super.pressesEnded(remaining,with:event)}
    }
    package override func pressesCancelled(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        heard = nil
        for press in presses { activeKeyPresses?.remove(press) }
        let remaining=owner?.pressedControls(presses,down:false) ?? presses
        if !remaining.isEmpty {super.pressesCancelled(remaining,with:event)}
    }
    package override func becomeFirstResponder() -> Bool {
        if owner?.keepsFocus(from: self) == true { return false } // a prevented pointerdown's touch (LLP 1005 §3)
        #if !os(tvOS)
        owner?.presenter?.session?.view?.installKeyboardProbe()
        #endif
        let wasFirst = isFirstResponder
        let wasDeferredBlur = deferredBlur
        let focusing = !wasFirst && touchPressing && markup != nil
        if focusing { focusingPress = true }
        becomingFirstResponder = true
        let focused = super.becomeFirstResponder()
        becomingFirstResponder = false
        if focused, isFirstResponder, wasDeferredBlur {
            clearDeferredBlur()
            if !touchPressing { markup?.pressing = false }
        }
        // Read-only selection has no editing-began delegate callback.
        if !focused || !isFirstResponder {
            if focusing { focusingPress = false }
        } else if !wasFirst, let owner {
            owner.presenter?.focus(owner.id)
            #if os(tvOS)
            owner.lookState(focus: true)
            owner.updateFocusRing()
            #else
            if !isEditable {
                owner.lookState(focus: true)
                owner.updateFocusRing()
            }
            #endif
        }
        if focused, !wasFirst, markup?.pressing == false { owner?.restyleMarkup() }
        return focused
    }
    /// `PointerRecognizer` is about to dispatch `pointerdown` for `touch` on
    /// this field, before UIKit delivers `touchesBegan` to the text view:
    /// freeze syntax reveal (on Markdown fields) and hold blur reflow on other
    /// Markdown fields so a `pointerdown` handler cannot shift text under the
    /// finger before UIKit places the tap.
    func earlyPressBegan(_ touch: UITouch) {
        let newPress = !touchPressing || pressEndPending
        pressEndPending = false
        pressGeneration &+= 1
        if newPress {
            scriptedDuringPress = nil
            focusingPress = false
            focusingTapPlacedCaret = false
            pressReachedView = false
            keyMovedDuringPress = false
        }
        pressSawTouch = true
        touchPressing = true
        if let win = self.window ?? touch.window { pressWindow = win }
        markup?.pressing = true
        WindowPresses.shared.addPressingArea(self)
        if earlyPressTouches == nil { earlyPressTouches = .weakObjects() }
        earlyPressTouches?.add(touch)
    }
    /// `PointerRecognizer` finished or cancelled `touch`: drop it from the
    /// early-press set and schedule thaw when no live field touch or gesture
    /// still holds the press (covering touches the view never receives).
    func earlyPressEnded(_ touch: UITouch) {
        earlyPressTouches?.remove(touch)
        guard touchPressing else { return }
        // Register any active gesture on the departing touch (such as a
        // selection handle or loupe) when the text view itself never saw it.
        attachPressGestures(from: [touch])
        pruneFinishedGestures()
        if pressHeldBy != nil || hasLiveFieldTouch(excluding: [], event: nil) {
            pressEndPending = false
            return
        }
        schedulePressEnd()
    }
    // A touch on the field is a press (`MarkdownEditing.pressing` and blur
    // deferral hold) until the turn after its last finger lifts: UIKit's text
    // interaction places a tap's caret as the touch ends, after the field hears it.
    package override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent?) {
        let newPress = !touchPressing || pressEndPending
        pressEndPending = false
        pressGeneration &+= 1
        if newPress {
            scriptedDuringPress = nil
            focusingPress = false
            focusingTapPlacedCaret = false
            keyMovedDuringPress = false
            pressSawTouch = false
        } else if !focusingPress {
            // A `pointerdown` handler's selection on an already-focused field
            // yields once the text view itself receives the touch.
            scriptedDuringPress = nil
        }
        pressReachedView = true
        touchPressing = true
        if let win = self.window ?? touches.first?.window { pressWindow = win }
        markup?.pressing = true
        WindowPresses.shared.addPressingArea(self)
        if pressTouches == nil { pressTouches = .weakObjects() }
        for touch in touches where touch.view == nil || touch.view?.isDescendant(of: self) == true {
            pressTouches?.add(touch)
            pressSawTouch = true
        }
        let wasTouch = handlingTouchEvent
        handlingTouchEvent = true
        defer { handlingTouchEvent = wasTouch }
        super.touchesBegan(touches, with: event)
    }
    package override func touchesMoved(_ touches: Set<UITouch>, with event: UIEvent?) {
        let wasTouch = handlingTouchEvent
        handlingTouchEvent = true
        defer { handlingTouchEvent = wasTouch }
        super.touchesMoved(touches, with: event)
    }
    package override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent?) {
        let wasTouch = handlingTouchEvent
        handlingTouchEvent = true
        super.touchesEnded(touches, with: event)
        handlingTouchEvent = wasTouch
        touchesLeft(touches, event)
    }
    package override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent?) {
        let wasTouch = handlingTouchEvent
        handlingTouchEvent = true
        super.touchesCancelled(touches, with: event)
        handlingTouchEvent = wasTouch
        touchesLeft(touches, event)
    }
    /// Monotonic counter incremented on every press start so a queued
    /// press-end from an earlier tap cannot clear a newer press.
    private var pressGeneration: UInt64 = 0
    /// Live touches `PointerRecognizer` froze ahead of `touchesBegan`.
    /// Optional so `UITextView(usingTextLayoutManager:)` leaves zeroed `nil` state.
    private var earlyPressTouches: NSHashTable<UITouch>?
    /// Live touches that began on this field and have not yet left it.
    /// Optional so `UITextView(usingTextLayoutManager:)` (whose factory init
    /// bypasses Swift stored-property initializers) leaves zeroed `nil` state.
    private var pressTouches: NSHashTable<UITouch>?
    /// The gestures that cancelled the press's touches and still track its
    /// finger, as the loupe's does.
    private var pressHeldBy: [UIGestureRecognizer]?
    var hasActivePressGesture: Bool { pressHeldBy != nil }
    deinit {
        guard let held = pressHeldBy else { return }
        for g in held { g.removeTarget(self, action: #selector(pressGestureChanged(_:))) }
    }
    private func attachPressGestures(from touches: some Sequence<UITouch>) {
        var held = pressHeldBy ?? []
        for touch in touches where touch.view?.isDescendant(of: self) == true {
            for g in touch.gestureRecognizers ?? [] where g.state == .began || g.state == .changed {
                if held.contains(where: { $0 === g }) { continue }
                g.addTarget(self, action: #selector(pressGestureChanged(_:)))
                held.append(g)
            }
        }
        pressHeldBy = held.isEmpty ? nil : held
        if pressHeldBy != nil, focusingTapPlacedCaret { scriptedDuringPress = nil }
    }
    private func pruneFinishedGestures() {
        guard var held = pressHeldBy else { return }
        held.removeAll { g in
            let active = g.state == .began || g.state == .changed
            if !active { g.removeTarget(self, action: #selector(pressGestureChanged(_:))) }
            return !active
        }
        pressHeldBy = held.isEmpty ? nil : held
    }
    private func heldByWatchedGesture(_ touch: UITouch) -> Bool {
        guard let held = pressHeldBy else { return false }
        return (touch.gestureRecognizers ?? []).contains { g in
            (g.state == .began || g.state == .changed) && held.contains(where: { $0 === g })
        }
    }
    private func hasLiveFieldTouch(excluding ended: Set<UITouch>, event: UIEvent?) -> Bool {
        for touch in earlyPressTouches?.allObjects ?? [] {
            let gone = ended.contains(touch) || touch.phase == .ended || touch.phase == .cancelled
            let outside = touch.view != nil && touch.view?.isDescendant(of: self) == false
            if gone || outside { earlyPressTouches?.remove(touch); continue }
            if !heldByWatchedGesture(touch) { return true }
        }
        for touch in pressTouches?.allObjects ?? [] {
            let gone = ended.contains(touch) || touch.phase == .ended || touch.phase == .cancelled
            let outside = touch.view != nil && touch.view?.isDescendant(of: self) == false
            if gone || outside { pressTouches?.remove(touch); continue }
            if !heldByWatchedGesture(touch) { return true }
        }
        #if !os(tvOS)
        if isMultipleTouchEnabled {
            let others = (event?.allTouches ?? []).subtracting(ended)
            for touch in others where touch.phase != .ended && touch.phase != .cancelled {
                if let view = touch.view, view.isDescendant(of: self), !heldByWatchedGesture(touch) { return true }
            }
        }
        #endif
        return false
    }
    /// Whether this field still holds a touch press. A press whose touches all
    /// ended or went away without telling the field (a menu taking the tap) is
    /// retired here instead; `restyle` thaws its reveal unless a blur waits on it.
    func hasLiveTouchPress(restyle: Bool = true) -> Bool {
        guard touchPressing else { return false }
        if pressEndPending { return true }
        pruneFinishedGestures()
        if pressHeldBy != nil { return true }
        let detached = pressWindow != nil && window !== pressWindow
        let deadTouches = pressSawTouch && !hasLiveFieldTouch(excluding: [], event: nil)
        guard detached || deadTouches else { return true }
        touchPressing = false
        pressSawTouch = false
        pressGeneration &+= 1
        pressWindow = nil
        earlyPressTouches?.removeAllObjects()
        pressTouches?.removeAllObjects()
        scriptedDuringPress = nil
        focusingPress = false
        focusingTapPlacedCaret = false
        pressReachedView = false
        keyMovedDuringPress = false
        WindowPresses.shared.removePressingArea(self)
        if restyle, !deferredBlur, let markup, markup.pressing {
            markup.pressing = false
            owner?.restyleMarkup(selectionMoved: isFirstResponder)
        }
        return false
    }
    /// `touches` left the field: the press goes on while another finger is
    /// down on it, or while a gesture that took them goes on.
    func touchesLeft(_ touches: Set<UITouch>, _ event: UIEvent?) {
        guard touchPressing else { return }
        for touch in touches {
            pressTouches?.remove(touch)
            earlyPressTouches?.remove(touch)
        }
        let others = (event?.allTouches ?? []).subtracting(touches)
        // Attach active gestures before checking other live fingers, so a
        // touch cancelled by a gesture while a second finger is down is
        // watched immediately and ignored when the second finger later lifts.
        attachPressGestures(from: touches)
        attachPressGestures(from: others)
        pruneFinishedGestures()
        if pressHeldBy != nil || hasLiveFieldTouch(excluding: touches, event: event) {
            pressEndPending = false
            return
        }
        schedulePressEnd()
    }
    /// The window heard a lift this field did not: the press ends if no
    /// touch on the field or gesture that took one is left.
    func pressLiftedUnheard() {
        guard touchPressing else { return }
        pruneFinishedGestures()
        guard pressHeldBy == nil, !hasLiveFieldTouch(excluding: [], event: nil) else { return }
        schedulePressEnd()
    }
    @objc func pressGestureChanged(_ g: UIGestureRecognizer) {
        guard g.state == .ended || g.state == .cancelled || g.state == .failed else { return }
        g.removeTarget(self, action: #selector(pressGestureChanged(_:)))
        if var held = pressHeldBy {
            held.removeAll { $0 === g }
            pressHeldBy = held.isEmpty ? nil : held
        }
        pruneFinishedGestures()
        guard touchPressing, pressHeldBy == nil, !hasLiveFieldTouch(excluding: [], event: nil) else { return }
        schedulePressEnd()
    }
    private func schedulePressEnd() {
        guard !pressEndPending else { return }
        pressEndPending = true
        let generation = pressGeneration
        DispatchQueue.main.async { [weak self] in
            guard let self, pressGeneration == generation else { return }
            pressEndPending = false
            guard touchPressing,
                  pressHeldBy == nil,
                  !hasLiveFieldTouch(excluding: [], event: nil) else { return }
            let scripted = scriptedDuringPress?.selection
            let reachedView = pressReachedView
            let keyMoved = keyMovedDuringPress
            scriptedDuringPress = nil
            focusingPress = false
            focusingTapPlacedCaret = false
            pressReachedView = false
            keyMovedDuringPress = false
            if let markup, reachedView, isFirstResponder, markedTextRange == nil, !keyMoved {
                if let scripted, scripted.end <= textStorage.length {
                    placingCaret = true
                    markupSelection = scripted.range
                    markupLength = textStorage.length
                    if let owner, let fields = owner.presenter?.fieldSelections {
                        fields.restoreScripted(owner, scripted)
                    } else if selectedRange != scripted.range {
                        selectedRange = scripted.range
                    }
                    placingCaret = false
                    markup.bookmark = selectedRange
                } else {
                    let live = selectedRange
                    let placed = markup.place(live, from: nil, in: textStorage, press: true)
                    if placed != live {
                        placingCaret = true
                        markupSelection = placed
                        selectedRange = placed
                        placingCaret = false
                    }
                }
            }
            touchPressing = false
            pressSawTouch = false
            let pressWin = activePressWindow
            pressWindow = nil
            WindowPresses.shared.removePressingArea(self)
            if deferredBlur {
                if !WindowPresses.shared.hasActivePress(in: deferredBlurWindow ?? pressWin ?? window) {
                    clearDeferredBlur()
                    markup?.pressing = false
                    if markup != nil { owner?.restyleMarkup() }
                }
            } else {
                markup?.pressing = false
                if markup != nil { owner?.restyleMarkup(selectionMoved: true) }
            }
            WindowPresses.shared.flushDeferredBlurs(in: pressWin ?? window)
        }
    }
    func flushDeferredBlur() {
        guard deferredBlur else { return }
        clearDeferredBlur()
        guard !isFirstResponder, let markup else { return }
        pressGeneration &+= 1
        markup.pressing = false
        owner?.restyleMarkup()
    }
    func clearDeferredBlur() {
        deferredBlur = false
        deferredBlurWindow = nil
        WindowPresses.shared.removeDeferredBlur(self)
    }
    package override func resignFirstResponder() -> Bool {
        let wasFirst = isFirstResponder
        if wasFirst, markedTextRange == nil { markup?.bookmark = selectedRange }
        let resigned = super.resignFirstResponder()
        if resigned, wasFirst { ResignTrace.resigned(self, node: owner?.id) }
        if resigned, wasFirst {
            activeKeyPresses?.removeAllObjects()
            keyMovedDuringPress = false
            if let markup {
                scriptedDuringPress = nil
                focusingPress = false
                focusingTapPlacedCaret = false
                pressReachedView = false
                if hasLiveTouchPress(restyle: false) {
                    // Keep this field's own active contact registered across
                    // resignation; `schedulePressEnd()` collapses on release.
                    deferredBlur = true
                    deferredBlurWindow = window ?? pressWindow
                    markup.pressing = true
                    WindowPresses.shared.addDeferredBlur(self)
                } else if WindowPresses.shared.hasActivePress(in: window, excluding: self) {
                    pressEndPending = false
                    pressGeneration &+= 1
                    deferredBlur = true
                    deferredBlurWindow = window
                    let generation = pressGeneration
                    markup.pressing = true
                    WindowPresses.shared.addDeferredBlur(self)
                    DispatchQueue.main.async { [weak self] in
                        guard let self, deferredBlur, pressGeneration == generation else { return }
                        if WindowPresses.shared.hasActivePress(in: deferredBlurWindow ?? window) || hasLiveTouchPress(restyle: false) { return }
                        flushDeferredBlur()
                    }
                } else {
                    let pressWin = activePressWindow
                    pressEndPending = false
                    pressSawTouch = false
                    pressGeneration &+= 1
                    pressWindow = nil
                    earlyPressTouches?.removeAllObjects()
                    pressTouches?.removeAllObjects()
                    if let held = pressHeldBy {
                        for g in held { g.removeTarget(self, action: #selector(pressGestureChanged(_:))) }
                        pressHeldBy = nil
                    }
                    WindowPresses.shared.removePressingArea(self)
                    clearDeferredBlur()
                    markup.pressing = false
                    owner?.restyleMarkup()
                    WindowPresses.shared.flushDeferredBlurs(in: pressWin ?? window)
                }
            }
        }
        // UITextView's editing delegate omits read-only selection sessions.
        // They still blur in HTML, and the app must be able to remove its
        // transient selection surface after focus moves elsewhere.
        #if os(tvOS)
        // tvOS text views do not edit, so every session is read-only.
        if resigned, wasFirst, let owner {
            owner.presenter?.blur(owner.id)
            owner.lookState(focus: false)
            owner.updateFocusRing()
        }
        #else
        if resigned, wasFirst, let owner {
            if !isEditable { owner.presenter?.blur(owner.id) }
            if !isEditable || owner.pressPaint.focusShown {
                owner.lookState(focus: false)
                owner.updateFocusRing()
            }
        }
        #endif
        return resigned
    }
    package override func didMoveToWindow() {
        super.didMoveToWindow()
        if window == nil {
            let leftWindow = pressWindow ?? deferredBlurWindow
            touchPressing = false
            pressSawTouch = false
            pressEndPending = false
            keyMovedDuringPress = false
            pressWindow = nil
            activeKeyPresses?.removeAllObjects()
            earlyPressTouches?.removeAllObjects()
            pressTouches?.removeAllObjects()
            if let held = pressHeldBy {
                for g in held { g.removeTarget(self, action: #selector(pressGestureChanged(_:))) }
                pressHeldBy = nil
            }
            WindowPresses.shared.removePressingArea(self)
            flushDeferredBlur()
            // The press ends with its touches, on a field that never took the focus too.
            if let markup, markup.pressing {
                pressGeneration &+= 1
                markup.pressing = false
                owner?.restyleMarkup()
            }
            WindowPresses.shared.flushDeferredBlurs(in: leftWindow)
            #if os(iOS)
            owner?.presenter?.editorDetached(self)
            #endif
            ResignTrace.detached(self, node: owner?.id)
        }
    }
    package override var keyCommands: [UIKeyCommand]? {
        #if os(tvOS)
        // tvOS text views do not edit.
        return super.keyCommands
        #else
        guard markup != nil, isEditable else { return super.keyCommands }
        let copy = UIKeyCommand(title: "Copy Plain Text", action: #selector(copyPlainText), input: "c", modifierFlags: [.command, .shift])
        guard owner?.isMarkdown == true else { return (super.keyCommands ?? []) + [copy] }
        return (super.keyCommands ?? []) + [
            UIKeyCommand(title: "Bold", action: #selector(markupBold), input: "b", modifierFlags: .command),
            UIKeyCommand(title: "Italic", action: #selector(markupItalic), input: "i", modifierFlags: .command),
            UIKeyCommand(title: "Link", action: #selector(markupLink), input: "k", modifierFlags: .command),
            copy,
        ]
        #endif
    }
    @objc private func markupBold() { owner?.formatMarkup("bold") }
    @objc private func markupItalic() { owner?.formatMarkup("italic") }
    @objc private func markupLink() { owner?.editMarkupLink() }
    @objc package func copyPlainText() {
        // tvOS has no pasteboard.
        #if os(iOS)
        guard markup != nil, selectedRange.length > 0, let plain = MarkdownLink.installed?.plain(text, range: selectedRange, atoms: owner?.props["atoms"] ?? "", faces: owner?.props["atomFaces"] ?? "", plain: owner?.isMarkdown != true, spoken: false) else { return }
        (pasteboard ?? .general).string = plain
        #endif
    }
    // DOM's clipboard events, before the editor's own (Clipboard.swift).
    package override func copy(_ sender: Any?) {
        NodeView.fieldEdit(owner, #selector(NodeView.copy(_:))) {
            guard let markup else { super.copy(sender); return }
            #if os(iOS)
            let range = markup.copyRange(selectedRange, in: textStorage)
            if range.length > 0 { (pasteboard ?? .general).string = (text as NSString).substring(with: range) }
            #endif
        }
    }
    package override func cut(_ sender: Any?) { NodeView.fieldEdit(owner, #selector(NodeView.cut(_:))) { super.cut(sender) } }
    package override func paste(_ sender: Any?) {
        NodeView.fieldEdit(owner, #selector(NodeView.paste(_:))) {
            if super.canPerformAction(#selector(paste(_:)), withSender: sender) { super.paste(sender) }
        }
    }
    #if os(iOS)
    /// The pasteboard `canPerformAction` inspects; nil uses `UIPasteboard.general`.
    var pasteboard: UIPasteboard?
    package override func pasteAndMatchStyle(_ sender: Any?) { paste(sender) }
    package override func canPerformAction(_ action: Selector, withSender sender: Any?) -> Bool {
        if let owner, owner.fieldIsEditable, owner.pastesFiles(action, on: pasteboard) { return true }
        return super.canPerformAction(action, withSender: sender)
    }
    #endif
    // Keep TextKit's lines in their computed CSS line boxes (`setLineHeight`), and the
    // node's `direction` the base (LLP 1001 §1). Updating storage attributes
    // preserves the value and selected range; replacing attributedText would
    // reset a selection (including a read-only one).
    func applyLineHeight(_ height: CGFloat?, direction: NSWritingDirection) {
        // A fixed pitch already includes leading. TextKit must not add the font's again.
        if let manager = textLayoutManager, manager.usesFontLeading != (height == nil) {
            manager.usesFontLeading = height == nil
        }
        let paragraph = NSMutableParagraphStyle()
        paragraph.alignment = textAlignment
        paragraph.baseWritingDirection = direction
        paragraph.setLineHeight(height, font: font ?? UIFont.systemFont(ofSize: 16))
        let attributes: [NSAttributedString.Key: Any] = [.paragraphStyle: paragraph]
        textStorage.addAttributes(attributes, range: NSRange(location: 0, length: textStorage.length))
        typingAttributes.merge(attributes) { _, authored in authored }
    }
    var placeholder = "" { didSet { setNeedsDisplay() } }
    private var lastDrawnSize = CGSize.zero, lastDrawnInset = UIEdgeInsets.zero
    // What `draw` paints (the placeholder, the decorations' lines) is laid
    // out across the view's size and inset, so a new size or inset draws it
    // again. Checked after layout, which a new size reaches however it is set
    // (`frame`, `bounds`, the layer). The view's `topLeft` content mode keeps
    // Core Animation from scaling the last drawing to the bounds an animation
    // shows, as `scaleToFill` would: a placeholder stretched sideways as a
    // docked composer narrows with the keys.
    package override func layoutSubviews() {
        super.layoutSubviews()
        guard bounds.size != lastDrawnSize || textContainerInset != lastDrawnInset else { return }
        if decorations?.drawsLines == true || owner?.drawsFieldLines == true || (!placeholder.isEmpty && !hasText) { setNeedsDisplay() }
    }
    /// The authored `::placeholder` colour (LLP 1104 D3); nil, UIKit's.
    package var placeholderColor: UIColor?
    // A scroll view's own drawing does not move with its content: the
    // decorations' lines and visible placeholder are drawn again at each offset.
    package override var contentOffset: CGPoint {
        didSet {
            if contentOffset != oldValue,
               decorations?.drawsLines == true || owner?.drawsFieldLines == true || (text.isEmpty && !placeholder.isEmpty) {
                setNeedsDisplay()
            }
        }
    }
    /// The placeholder it draws may be in the tint: drawn again as the tint changes
    package override func tintColorDidChange() {
        super.tintColorDidChange()
        if text.isEmpty, !placeholder.isEmpty { setNeedsDisplay() }
    }
    package override func draw(_ rect: CGRect) {
        lastDrawnSize = bounds.size; lastDrawnInset = textContainerInset
        super.draw(rect)
        decorations?.drawLines(in: self)
        if !text.isEmpty, let owner, let lines = owner.fieldDrawnLines(currentColor: owner.fieldInk, force: markup != nil) {
            drawFieldLines(lines)
        }
        if text.isEmpty, !placeholder.isEmpty {
            // Where the first line of text sits, however short the content
            // box: what overflows the view is clipped, as the web clips a
            // textarea's placeholder at its padding box. The container starts
            // in content coordinates; bounds.origin is the scroll offset.
            // String drawing drops a line its rect cannot hold whole, so the
            // rect is one line taller than what the view shows.
            let box = CGRect(origin: .zero, size: bounds.size).inset(by: textContainerInset)
            let font = font ?? UIFont.systemFont(ofSize: 16)
            let placeholderInk = placeholderColor ?? ThemeRoles.color("placeholder", in: self, or: UIColor.placeholderText)
            var attributes: [NSAttributedString.Key: Any] = [
                .font: font,
                .foregroundColor: placeholderInk,
            ]
            if let owner {
                attributes.merge(owner.fieldDecorationAttributes(currentColor: placeholderInk)) { _, next in next }
            }
            attributes[.paragraphStyle] = typingAttributes[.paragraphStyle]
            // A Markdown editor's placeholder sits at its first line's start
            // (LLP 1045 D11): string drawing aligns natural text by the app's
            // layout direction, not the paragraph's, so the side is said.
            if let markup {
                let style = (attributes[.paragraphStyle] as? NSParagraphStyle)?.mutableCopy() as? NSMutableParagraphStyle ?? NSMutableParagraphStyle()
                let direction = markup.direction(at: 0)
                style.baseWritingDirection = direction
                style.alignment = direction == .rightToLeft ? .right : .left
                attributes[.paragraphStyle] = style
            }
            let paragraph = attributes[.paragraphStyle] as? NSParagraphStyle
            let lineHeight = max(font.lineHeight, paragraph?.minimumLineHeight ?? 0) + (paragraph?.lineSpacing ?? 0)
            let height = max(0, bounds.height - textContainerInset.top) + lineHeight
            let drawn = CGRect(x: box.minX, y: box.minY, width: max(0, box.width), height: height)
            (placeholder as NSString).draw(with: drawn, options: .usesLineFragmentOrigin, attributes: attributes, context: nil)
            if let lines = owner?.fieldDrawnLines(currentColor: placeholderInk), let context = UIGraphicsGetCurrentContext() {
                let shown = NSAttributedString(string: placeholder, attributes: attributes)
                lines.stroke(FieldLines.segments(of: shown, in: drawn, wraps: true), font: font, in: context)
            }
        }
    }
}

extension NodeView {
    /// A single-line field is the element VoiceOver reaches: it carries the
    /// node's name and identifier (found by `tree --ax`, LLP 1080.002).
    func applyFieldName(_ f: UITextField) {
        f.accessibilityLabel = props["accessibilityLabel"]
        f.accessibilityIdentifier = props["testId"]
    }
    // CSS auto leaves UIKit's editor tint alone. An explicit caret colour
    // also colours UIKit's selection handles and highlight.
    /// The caret's colour as the field's own tint (`ownTintColor`): nil where it is the tint itself
    var caretColor: UIColor? { ownTintColor("caret_color") }

    // HTML's hints apply to both editors. Email/URL/password input states
    // override author hints; textarea has no input type state or form owner.
    var inputCapitalization: UITextAutocapitalizationType {
        if textArea == nil, ["email", "url", "password"].contains((props["type"] ?? "").lowercased()) { return .none }
        switch (props["autocapitalize"] ?? "").lowercased() {
        case "off", "none": return .none
        case "words": return .words
        case "characters": return .allCharacters
        default: return .sentences
        }
    }
    var inputCorrection: UITextAutocorrectionType {
        if textArea == nil, ["email", "url", "password"].contains((props["type"] ?? "").lowercased()) { return .no }
        // On permits correction; UIKit's default also respects user preferences.
        return (props["autocorrect"] ?? "").lowercased() == "off" ? .no : .default
    }
    /// No correction (`autocorrect="off"`, or an email, URL or password
    /// input) keeps the text as typed, as HTML asks: no smart quotes or
    /// dashes either. Otherwise the keyboard's.
    var inputSmartQuotes: UITextSmartQuotesType { inputCorrection == .no ? .no : .default }
    var inputSmartDashes: UITextSmartDashesType { inputCorrection == .no ? .no : .default }

    var inputSpellChecking: UITextSpellCheckingType {
        switch props["spellcheck"] {
        case "false": return .no
        case "true": return .yes
        default: return .default
        }
    }
    var inputInlinePrediction: UITextInlinePredictionType {
        props["writingSuggestions"] == "false" ? .no : .default
    }
    #if os(iOS)
    @available(iOS 18.0, *)
    var inputWritingTools: UIWritingToolsBehavior {
        props["writingSuggestions"] == "false" ? .none : .default
    }
    #endif

    func makeTextArea() {
        // A container in a TextKit 2 stack makes the view TextKit 2. Never
        // access `layoutManager`: that would irreversibly switch back to TextKit 1.
        let f = TextArea(frame: .zero, textContainer: TextAreaContainer.stack())
        f.owner = self
        // A Markdown editor's colours and its atoms' pills are drawn for one
        // appearance: it restyles for another (light or dark, Increase
        // Contrast), as AppKit's does.
        f.registerForTraitChanges([UITraitUserInterfaceStyle.self, UITraitAccessibilityContrast.self]) { (view: TextArea, _: UITraitCollection) in
            if view.markup != nil { view.owner?.restyleMarkup() }
        }
        #if !os(tvOS)
        // A CGColor does not retain UIColor's semantic appearance. The
        // native textarea's drawn separator follows UIKit's trait change.
        f.registerForTraitChanges([UITraitUserInterfaceStyle.self, UITraitAccessibilityContrast.self]) { (view: TextArea, _: UITraitCollection) in
            if view.owner?.isNativeTextControl == true {
                view.layer.borderColor = UIColor.separator.resolvedColor(with: view.traitCollection).cgColor
            }
        }
        #endif
        f.backgroundColor = .clear
        f.contentMode = .topLeft
        f.textContainerInset = .zero
        f.textContainer.lineFragmentPadding = 0
        f.delegate = self
        #if os(iOS)
        // Not the screen's scroller: the status bar scrolls that (LLP 1115).
        f.scrollsToTop = false
        #endif
        (clipBox ?? self).addSubview(f)
        textArea = f
    }
    func configureMarkup() {
        guard let f = textArea as? TextArea else { return }
        #if os(iOS)
        f.pasteDelegate = usesAtomMarkup ? nil : self
        #endif
        if usesAtomMarkup {
            if f.markup == nil {
                f.markup = MarkdownLink.installed?.editor()
                applyTextAreaDecoration()
                claimEditorReveal()
            }
        } else if let editor = f.markup, f.markedTextRange == nil {
            // A contact on the field stays in `pressingAreas` until it ends,
            // whatever its markup: it holds other fields' deferred blurs.
            let storage = f.textStorage
            f.clearDeferredBlur()
            editor.detach(storage)
            f.typingAttributes = editor.plainAttributes
            f.markup = nil
            clearEditorReveal()
            (f as? TextArea)?.applyLineHeight(usedLineHeight, direction: fieldBaseDirection) // the field's own base, which the editor's plain look does not say
            applyTextAreaDecoration()
            f.atomsChanged()
        }
    }
    func applyTextArea(value: String?) {
        guard let f = textArea else { return }
        configureMarkup()
        if let value { writeValue(value, into: f) }
        restyleMarkupProps()
        restyleDecorations()
        #if !os(tvOS)
        f.isEditable = !disabled && props["editable"] != "false"
        #endif
        f.isSelectable = !disabled
        if disabled, f.isFirstResponder { f.resignFirstResponder() }
        let content = Autofill.contentType(props["autocomplete"], fallback: nil)
        // Unsaid, a textarea's Return inserts a line break under UIKit's default label.
        let returnKey = NodeView.returnKey(props["enterKeyHint"], unsaid: .default)
        var traitsChanged = f.autocapitalizationType != inputCapitalization || f.autocorrectionType != inputCorrection || f.spellCheckingType != inputSpellChecking || f.smartQuotesType != inputSmartQuotes || f.smartDashesType != inputSmartDashes || f.inlinePredictionType != inputInlinePrediction || f.textContentType != content || f.returnKeyType != returnKey
        f.returnKeyType = returnKey
        f.autocapitalizationType = inputCapitalization
        f.autocorrectionType = inputCorrection
        f.spellCheckingType = inputSpellChecking
        f.smartQuotesType = inputSmartQuotes
        f.smartDashesType = inputSmartDashes
        f.inlinePredictionType = inputInlinePrediction
        #if os(iOS)
        if #available(iOS 18.0, *) {
            if f.writingToolsBehavior != inputWritingTools { traitsChanged = true }
            f.writingToolsBehavior = inputWritingTools
        }
        #endif
        f.textContentType = content
        if traitsChanged, f.isFirstResponder { f.reloadInputViews() }
        f.accessibilityLabel = props["accessibilityLabel"]
        f.accessibilityIdentifier = props["testId"]
        (f as? TextArea)?.placeholder = props["placeholder"] ?? ""
    }
    func styleTextArea() {
        textArea?.textAlignment = NSTextAlignment(rawValue: textAlignmentCode) ?? .left
        guard let f = textArea, let t = text else { return }
        guard f.markedTextRange == nil else { layoutTextArea(); return }
        f.font = t.font(size: number("font_size", PageFacts.defaultRootFontSize), weight: Int(number("font_weight", 400)), family: Int(number("font_family")), italic: (style["font_style"]?.string) == "italic", numeric: Int(number("font_variant_numeric")),
            ligatures: Int(number("font_variant_ligatures")), stretch: CGFloat(number("font_stretch", 100)), variations: FontAxis.of(style),
            features: FontFeature.of(style))
        f.textColor = fieldInk
        f.tintColor = isNativeTextControl ? caretColor ?? ownTintColor("accent_color") : caretColor
        if isNativeTextControl {
            f.typingAttributes[.kern] = number("letter_spacing")
            f.textStorage.addAttribute(.kern, value: number("letter_spacing"), range: NSRange(location: 0, length: f.textStorage.length))
        }
        (f as? TextArea)?.placeholderColor = placeholderColor
        (f as? TextArea)?.configureNativeChrome(isNativeTextControl, cell: isCellField)
        (f as? TextArea)?.applyLineHeight(usedLineHeight, direction: fieldBaseDirection)
        applyTextAreaDecoration()
        restyleMarkup()
        f.setNeedsDisplay()
        layoutTextArea()
    }
    /// Apply or clear composed `text-decoration-*` on a `textarea`: plain fields update
    /// storage and typing attributes (preserving selection and skipping marked IME text),
    /// while Markdown editors keep their storage attributes intact and redraw in `draw(_:)`.
    package func applyTextAreaDecoration() {
        guard let f = textArea, f.markedTextRange == nil else { return }
        if (f as? TextArea)?.markup != nil {
            f.setNeedsDisplay()
            return
        }
        // Its text is drawn in subviews; a line it draws itself is drawn in its own `draw(_:)`.
        if drawsFieldLines { f.setNeedsDisplay() }
        let wanted = fieldDecorationAttributes(currentColor: fieldInk)
        let length = f.textStorage.length
        let typingMatches = Self.sameFieldDecoration(f.typingAttributes, wanted)
        let storageMatches = Self.attributedMatchesFieldDecoration(f.textStorage, wanted)
        guard !typingMatches || !storageMatches else { return }
        let update = {
            let savedSelection = f.selectedTextRange
            if length > 0 {
                let full = NSRange(location: 0, length: length)
                f.textStorage.beginEditing()
                for key in Self.fieldDecorationKeys { f.textStorage.removeAttribute(key, range: full) }
                if !wanted.isEmpty { f.textStorage.addAttributes(wanted, range: full) }
                f.textStorage.endEditing()
            }
            for key in Self.fieldDecorationKeys { f.typingAttributes.removeValue(forKey: key) }
            if !wanted.isEmpty { f.typingAttributes.merge(wanted) { _, next in next } }
            if let savedSelection, f.selectedTextRange != savedSelection {
                f.selectedTextRange = savedSelection
            }
        }
        if let selections = presenter?.fieldSelections { selections.quietly(update) } else { update() }
    }
    func layoutTextArea() {
        guard let area = textArea else { return }
        #if os(tvOS)
        area.frame = contentBox() // tvOS keeps its read-only presentation.
        #else
        if isNativeTextControl {
            area.frame = bounds
            if let r = kernelContentBox {
                // Layout's inset less what the drawn box lost to the pixel grid, so the text keeps
                // layout's width (`PixelGridIOS.swift`), and past what reach draws the box beyond its
                // laid-out frame (`laidOutOrigin`), so reach never moves the text (LLP 1123 D15)
                let o = laidOutOrigin
                area.textContainerInset = UIEdgeInsets(top: r.minY + o.y, left: r.minX + o.x,
                                                       bottom: max(0, layoutBounds.height - r.maxY) + bounds.height - layoutBounds.height - o.y,
                                                       right: max(0, layoutBounds.width - r.maxX) + bounds.width - layoutBounds.width - o.x)
            }
        } else { area.frame = contentBox() }
        layoutResizeGrip()
        #endif
    }
    /// The app's value into the editor: the changed middle only, with the
    /// selection carried through (LLP 1045 D5). The value the editor already
    /// shows changes nothing, so a composition and its selection stand. A
    /// different one is held while text is marked, the last one written,
    /// and applied when the composition ends (`FieldComposition.swift`).
    func writeValue(_ value: String, into f: UITextView, heldFilter: Bool? = nil) {
        let filtered = heldFilter ?? (presenter?.fieldSelections.inputSource == id && fieldIsTextEntry)
        if (f.text ?? "").utf16.elementsEqual(value.utf16) { pendingValue = nil; return }
        if f.markedTextRange != nil || presenter?.fieldSelections.holdsCompositionValue(self) == true { pendingFiltered = filtered; pendingValue = value; return }
        let direction = filtered ? presenter?.fieldSelections.current(self).direction : nil
        pendingValue = nil
        toldText = nil
        guard let edit = minimalTextEdit(from: f.text ?? "", to: value) else { return }
        // Native undo ranges refer to the old buffer. An external edit has
        // no position map for those ranges; discard only this view's history.
        f.undoManager?.removeAllActions()
        let selection = f.selectedRange
        let applyEdit = {
            if f.textStorage.length == 0 || edit.range.length == f.textStorage.length {
                f.text = value
            } else {
                f.textStorage.replaceCharacters(in: edit.range, with: NSAttributedString(string: edit.text, attributes: f.typingAttributes))
            }
        }
        let wasEmpty = (f.text ?? "").isEmpty
        if let editor = (f as? TextArea)?.markup {
            editor.carryingFrozenReveal(through: edit, filtered: filtered, applyEdit)
        } else {
            applyEdit()
        }
        if wasEmpty != value.isEmpty { f.setNeedsDisplay() }
        f.selectedRange = carrySelection(selection, through: edit, filtered: filtered)
        presenter?.fieldSelections.carried(self, direction: direction)
        // A selection the app set during the press moves with the text, as the live one does.
        if let area = f as? TextArea, let scripted = area.scriptedDuringPress?.selection {
            let carried = carrySelection(scripted.range, through: edit, filtered: filtered)
            area.scriptedDuringPress = ScriptedPressSelection(
                FieldSelection(start: carried.location, end: NSMaxRange(carried), direction: scripted.direction))
        }
        (f as? TextArea)?.markup?.bookmark = f.selectedRange
        restyleMarkup()
        applyTextAreaDecoration()
    }
    package func textView(_ textView: UITextView, shouldChangeTextIn range: NSRange, replacementText text: String) -> Bool {
        if let f = textView as? TextArea, f.takesEdits, let editor = f.markup, !editor.applying, f.markedTextRange == nil, !f.markingText,
           range.location != NSNotFound, NSMaxRange(range) <= f.textStorage.length {
            let replacing = { self.presenter?.fieldSelections.replacing.contains(self.id) == true }
            let initialIntent = f.deleteIntent(for: range, replacement: text)
            let initial = editor.rewrite(range, with: text, selection: f.selectedRange, intent: initialIntent, in: f.textStorage)
            if !replacing() {
                let allowed = initial.map { TextInputLimit.allows(length: f.textStorage.length, rewrite: $0, props: props) }
                    ?? TextInputLimit.allows(f.textStorage.string, range: range, replacement: text, props: props)
                guard allowed else { return false }
            }
            let before = f.textStorage.string
            guard presenter?.fieldSelections.shouldEdit(self, range: range, replacement: text, marked: false, stands: { [weak self, weak f] in self?.textArea === f }) ?? true else { return false }
            let clearInput = { self.presenter?.fieldSelections.inputDetails[self.id] = nil }
            // `beforeinput` may have changed `maxlength`, editability, markup mode,
            // selection, or source UTF-16 units.
            guard f.takesEdits, textArea === f, f.markedTextRange == nil, !f.markingText,
                  f.textStorage.string.utf16.elementsEqual(before.utf16) else {
                clearInput()
                return false
            }
            if let active = f.markup {
                guard !active.applying else {
                    clearInput()
                    return false
                }
                let liveIntent = f.deleteIntent(for: range, replacement: text)
                if let rewrite = active.rewrite(range, with: text, selection: f.selectedRange, intent: liveIntent, in: f.textStorage) {
                    guard replacing() || TextInputLimit.allows(length: f.textStorage.length, rewrite: rewrite, props: props) else {
                        clearInput()
                        return false
                    }
                    applyMarkup(rewrite, in: f, active)
                    return false
                }
            }
            guard replacing() || TextInputLimit.allows(f.textStorage.string, range: range, replacement: text, props: props) else {
                clearInput()
                return false
            }
            if f.markup != nil {
                f.changingText = true
                DispatchQueue.main.async { [weak f] in f?.changingText = false }
            }
            return true
        }
        return TextInputLimit.allows(textView.text ?? "", range: range, replacement: text, props: props)
            && presenter?.fieldSelections.shouldEdit(self, range: range, replacement: text, marked: textView.markedTextRange != nil) ?? true
    }
    /// The Markdown editor's edit in place of the native one (LLP 1045 D5),
    /// as one undo step through UIKit's own insertion.
    func applyMarkup(_ rewrite: MarkupRewrite, in f: TextArea, _ editor: MarkdownEditing) {
        #if !os(tvOS)
        editor.applying = true
        f.undoManager?.beginUndoGrouping()
        for edit in rewrite.edits.reversed() {
            let endOffset = NSMaxRange(edit.range)
            // Keep UIKit's smart insert/delete from eating adjacent hidden syntax
            // (such as the trailing space of a hidden `# ` or `> ` prefix).
            let bordersHidden = (edit.range.location > 0 && f.textStorage.attribute(.markupHidden, at: edit.range.location - 1, effectiveRange: nil) != nil)
                || (endOffset < f.textStorage.length && f.textStorage.attribute(.markupHidden, at: endOffset, effectiveRange: nil) != nil)
            if bordersHidden,
               let start = f.position(from: f.beginningOfDocument, offset: edit.range.location),
               let end = f.position(from: start, offset: edit.range.length),
               let range = f.textRange(from: start, to: end) {
                f.replace(range, withText: edit.text)
            } else {
                f.selectedRange = edit.range
                if edit.text.isEmpty { f.deleteBackward() } else { f.insertText(edit.text) }
            }
        }
        if let caret = rewrite.caret { f.selectedRange = NSRange(location: caret, length: 0) }
        f.undoManager?.endUndoGrouping()
        f.markupSelection = f.selectedRange
        f.markupLength = f.textStorage.length
        editor.applying = false
        if !rewrite.edits.isEmpty { textViewDidChange(f) }
        else { presenter?.fieldSelections.inputDetails[id] = nil }
        #endif
    }
    package func textViewDidChange(_ textView: UITextView) {
        if let editor = (textView as? TextArea)?.markup, editor.applying || editor.styling { return }
        if let f = textView as? TextArea {
            f.scriptedDuringPress = nil
            f.pressReachedView = false
        }
        textView.setNeedsDisplay()
        if let f = textView as? TextArea, let editor = f.markup, !editor.pressing {
            setEditorReveal(f.isFirstResponder ? f.selectedRange : nil)
        }
        if hearsComposition, textView.markedTextRange != nil, presenter?.fieldSelections.isComposing(self) != true {
            guard presenter?.fieldSelections.beginComposition(self, value: toldText ?? props["value"] ?? "") ?? true else {
                textView.unmarkText(); return
            }
        }
        if !disabled { typedText(textView.text ?? "") }
        if textView.markedTextRange == nil { presenter?.fieldSelections.finishComposition(self, value: textView.text ?? "") }
        if textView.markedTextRange == nil, presenter?.fieldSelections.holdsCompositionValue(self) != true, let held = pendingValue {
            writeValue(held, into: textView, heldFilter: pendingFiltered)
        }
        configureMarkup()
        restyleMarkup()
        applyBaseDirection(to: textView) // an undo brings back the attributes of the text it restores
        applyTextAreaDecoration()
        publishMarkupSelection()
        presenter?.revealCaret(of: self)
    }
}
#endif
