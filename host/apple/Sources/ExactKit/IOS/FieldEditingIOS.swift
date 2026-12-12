// A text field's editing as NodeView hears it from UIKit (UITextFieldDelegate):
// a value written through composition with the caret carried, each change's
// `input`, and the focus, reveal, commit and blur as editing begins and ends.
#if os(iOS) || os(tvOS)
import UIKit

extension NodeView {
    package func textField(_ textField: UITextField, shouldChangeCharactersIn range: NSRange, replacementString string: String) -> Bool {
        guard !disabled, !inert, props["editable"] != "false" else { return false }
        if props["emojiPicker"] == "true" {
            if EmojiSelection.accepts(string) { presenter?.typed(id, string, input: handlers.contains("input")) }
            return false
        }
        if props["type"]?.lowercased() == "number", textField.markedTextRange == nil {
            let filtered = NumberStepping.insertion(string, in: textField.text ?? "", range: range)
            if filtered != string {
                guard !filtered.isEmpty,
                      TextInputLimit.allows(textField.text ?? "", range: range, replacement: filtered, props: props),
                      let start = textField.position(from: textField.beginningOfDocument, offset: range.location),
                      let end = textField.position(from: start, offset: range.length),
                      let edit = textField.textRange(from: start, to: end) else { return false }
                textField.replace(edit, withText: filtered)
                fieldChanged()
                return false
            }
        }
        return TextInputLimit.allows(textField.text ?? "", range: range, replacement: string, props: props)
            && (presenter?.fieldSelections.shouldEdit(self, range: range, replacement: string, marked: textField.markedTextRange != nil) ?? true)
    }

    package func textFieldShouldClear(_ textField: UITextField) -> Bool {
        guard !disabled, !inert, props["editable"] != "false" else { return false }
        return presenter?.fieldSelections.shouldEdit(self, range: NSRange(location: 0, length: (textField.text ?? "").utf16.count), replacement: "", marked: textField.markedTextRange != nil) ?? true
    }

    /// As `writeValue(_:into:)` for a text view: the value the field already
    /// shows changes nothing, so a composition and its selection stand; a
    /// different one is held while text is marked and applied when the
    /// composition ends; with nothing marked it replaces the text, the
    /// caret carried through the changed middle.
    func writeValue(_ value: String, into f: UITextField, heldFilter: Bool? = nil) {
        let filtered = heldFilter ?? (presenter?.fieldSelections.inputSource == id && fieldIsTextEntry)
        if (f.text ?? "").utf16.elementsEqual(value.utf16) { pendingValue = nil; return }
        if f.markedTextRange != nil || presenter?.fieldSelections.holdsCompositionValue(self) == true { pendingFiltered = filtered; pendingValue = value; return }
        pendingValue = nil
        toldText = nil
        replaceFieldText(value, in: f, filtered: filtered) { f.text = $0 }
    }

    /// Replaces `f`'s text with `value` via `write`, carrying the caret through the changed middle
    /// and clearing native undo actions (`docs/contract-grammar.md`). Shared by page fields and
    /// header search fields.
    package func replaceFieldText(_ value: String, in f: UITextField, filtered: Bool? = nil, write: (String) -> Void) {
        let current = f.text ?? ""
        guard let edit = minimalTextEdit(from: current, to: value) else { return }
        let isFiltered = filtered ?? (presenter?.fieldSelections.inputSource == id && fieldIsTextEntry)
        let direction = isFiltered ? presenter?.fieldSelections.current(self).direction : nil
        var selection = NSRange(location: current.utf16.count, length: 0)
        if let r = f.selectedTextRange {
            selection = NSRange(location: f.offset(from: f.beginningOfDocument, to: r.start), length: f.offset(from: r.start, to: r.end))
        }
        // Native undo ranges describe the buffer being replaced.
        f.undoManager?.removeAllActions()
        write(value)
        let carried = carrySelection(selection, through: edit, filtered: isFiltered)
        if let start = f.position(from: f.beginningOfDocument, offset: carried.location), let end = f.position(from: start, offset: carried.length) {
            f.selectedTextRange = f.textRange(from: start, to: end)
        }
        presenter?.fieldSelections.carried(self, direction: direction)
    }
    @objc func fieldChanged() {
        if props["emojiPicker"] == "true", let field {
            let value = field.text ?? ""
            field.text = ""
            if !disabled, EmojiSelection.accepts(value) { presenter?.typed(id, value, input: handlers.contains("input")) }
            return
        }
        // UIKit says so at each change, the text an input method has marked
        // included: the app hears the field's text as it stands, and only
        // then does a value held while it composed apply
        // (`FieldComposition.swift`). Writing it first told the app its own
        // held value in place of the committed text.
        if let f = field, hearsComposition, f.markedTextRange != nil, presenter?.fieldSelections.isComposing(self) != true {
            guard presenter?.fieldSelections.beginComposition(self, value: toldText ?? props["value"] ?? "") ?? true else {
                f.unmarkText()
                return
            }
        }
        if !disabled { typedText(field?.text ?? "") }
        if stepper != nil { updateNumberStepper() } // the stepper shows what the field holds (LLP 1116.007 D4)
        if let f = field, f.markedTextRange == nil { presenter?.fieldSelections.finishComposition(self, value: f.text ?? "") }
        if let f = field, f.markedTextRange == nil, presenter?.fieldSelections.holdsCompositionValue(self) != true, let held = pendingValue {
            writeValue(held, into: f, heldFilter: pendingFiltered)
        }
        applyFieldDirection() // a `direction` that came while it composed
        applyFieldDecoration()
        // The edit's `input` ran: the field is shown again, as a browser
        // scrolls a field being typed into back into view, and as UIKit's list
        // keeps a row the edit grew above the keys (LLP 1116.003 D2.1).
        if let p = presenter, p.keyboardInset > 0 || p.keyboardShownForEditor, p.editor === self {
            if ExactEnv.agentFreezes { p.reveal(self) } else { UIView.animate(withDuration: 0.25) { p.reveal(self) } }
        }
    }
    @objc package func textFieldDidBeginEditing(_ textField: UITextField) {
        presenter?.collections.pinsChanged()
        presenter?.editing = self
        // The keyboard is already up (another field had it): it will not
        // move, so this field is revealed here, as a browser scrolls a
        // newly focused field into view.
        if let p = presenter, p.keyboardInset > 0 || p.keyboardShownForEditor, !p.preventingFocusScroll {
            if ExactEnv.agentFreezes {
                p.reveal(self)
            } else {
                UIView.animate(withDuration: 0.25) { p.reveal(self) }
            }
        }
        presenter?.focus(id)
        lookState(focus: true)
        updateFocusRing()
        (textField as? TextField)?.showFieldLines() // under the editor's text now
    }
    /// The selection moved: a person's non-collapsed one is a `select`
    /// (x2apps codeedit #2, `FieldSelections`).
    @objc package func textFieldDidChangeSelection(_ textField: UITextField) {
        if textField.markedTextRange == nil { finishSilentUnmark(text: textField.text ?? "") }
        presenter?.fieldSelections.changed(self)
        (textField as? TextField)?.showFieldLines() // the editor may have scrolled its text
    }
    @objc package func textFieldDidEndEditing(_ textField: UITextField) {
        presenter?.collections.pinsChanged()
        if presenter?.editing === self { presenter?.editing = nil }
        presenter?.fieldSelections.endCompositionBeforeBlur(self, value: textField.text ?? "")
        presenter?.commitEdit(id, textField.text ?? "", change: handlers.contains("change"), endingEditing: true)
        presenter?.blur(id)
        lookState(focus: false)
        updateFocusRing()
        (textField as? TextField)?.showFieldLines() // under the field's own text again
        if let p = presenter {
            DispatchQueue.main.async { [weak p] in
                p?.reconcileWriterHeldPinnedRoom()
            }
        }
    }
}
#endif
