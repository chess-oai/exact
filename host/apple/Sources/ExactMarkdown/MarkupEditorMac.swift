// @ref LLP 1045 D5, D6 — AppKit editing stays on TextKit 2 and native undo.
#if os(macOS)
import AppKit
import ExactKit

extension NodeView {
    func markdownRestyle(selectionMoved: Bool = false) {
        guard usesAtomMarkup, let f = textArea as? TextArea, let editor = f.markup as? MarkupEditor, let t = text,
              !f.hasMarkedText(), let storage = f.textStorage else { return }
        var look = MarkupEditor.Look(
            font: { size, weight, family, italic in t.font(size: size, weight: weight, family: family, italic: italic) },
            size: number("font_size", PageFacts.defaultRootFontSize), weight: Int(number("font_weight", 400)), family: Int(number("font_family")),
            italic: (style["font_style"]?.string) == "italic", lineHeight: usedLineHeight, ink: color("text_color", .textColor))
        look.letterSpacing = number("letter_spacing")
        f.effectiveAppearance.performAsCurrentDrawingAppearance { look.secondaryOpacity = NSColor.secondaryLabelColor.alphaComponent }
        look.accent = channels("accent_color").map(TextEngine.color) ?? .controlAccentColor
        look.atoms = markdownAtoms
        look.atoms.hovered = f.hoveredAtom ?? -1
        look.node = self
        look.lineScale = f.pixelScale ?? 1
        look.atoms.emphasized = f.window?.isKeyWindow ?? true
        look.paragraphDirs = isMarkdown ? (props["paragraphDirs"] ?? "") : ""
        look.rtl = markdownRTL
        look.alignment = markupAlignment
        if let content = f.textContentStorage, content.delegate !== editor { content.delegate = editor }
        // A field without the focus shows no block's syntax, while keeping
        // its selection for inline-atom `:checked` styling.
        let selection = f.selectedRange()
        let layoutChanged = editor.restyle(storage, selection: selection, focused: f.focused, look: look, undo: f.undoManager, selectionMoved: selectionMoved)
        (f.textContainer as? TextAreaContainer)?.syncRectangularLayout()
        let reveal: NSRange? = editor.pressing ? editor.frozenReveal : (f.focused ? selection : nil)
        if updateEditorReveal(reveal, layoutChanged: layoutChanged), style["field_sizing"]?.string == "content" {
            presenter?.session?.remeasureEditor(id)
        }
        f.typingAttributes = editor.typingAttributes(look, caret: selection.location)
        if storage.length == 0 { f.needsDisplay = true }
        DispatchQueue.main.async { [weak f] in f?.atomsChanged() }
    }

    @discardableResult func markdownFormat(_ command: String, argument: String = "", selection override: NSRange? = nil) -> Bool {
        guard props["markup"] == "markdown", let f = textArea as? TextArea, let editor = f.markup as? MarkupEditor, f.isEditable, !disabled,
              !f.hasMarkedText(), !editor.applying else { return false }
        let selection = override ?? (f.window?.firstResponder === f ? f.selectedRange() : (editor.bookmark ?? f.selectedRange()))
        // A link field can own the responder when its format arrives.
        // Capture its bookmark first, then return native editing ownership
        // before insertText so the command gets the editor's undo transaction.
        editor.applying = true
        if f.window?.firstResponder !== f, f.window?.makeFirstResponder(f) != true { editor.applying = false; return false }
        var source = f.string, at = selection
        // Return keeps the hidden source the selection holds, as typing does.
        if command == "newline", let storage = f.textStorage, NSMaxRange(selection) <= storage.length,
           let kept = editor.newline(over: selection, in: storage) { (source, at) = kept }
        guard let result = MarkupCommands.edit(source, selection: at, command: command, argument: argument) else { editor.applying = false; return false }
        let before = f.string
        let edit = minimalTextEdit(from: before, to: result.source)
        if let edit, presenter?.fieldSelections.replacing.contains(id) != true,
           !TextInputLimit.allows(before, range: edit.range, replacement: edit.text, props: props) {
            editor.applying = false
            presenter?.fieldSelections.clearInputDetails(id)
            return false
        }
        f.breakUndoCoalescing()
        var changed = false
        if let edit {
            let previousReveal = editor.frozenReveal
            f.undoManager?.beginUndoGrouping()
            editor.carryingFrozenReveal(through: edit, filtered: false) { f.insertText(edit.text, replacementRange: edit.range) }
            changed = !f.string.utf16.elementsEqual(before.utf16)
            if changed {
                if f.string.utf16.elementsEqual(result.source.utf16) {
                    assert(NSMaxRange(result.selection) <= (f.string as NSString).length)
                    f.setSelectedRange(result.selection)
                }
            } else {
                editor.restoreFrozenReveal(previousReveal)
            }
            f.undoManager?.endUndoGrouping()
            if changed { f.undoManager?.setActionName(command == "newline" ? "Typing" : "Markdown \(command)") }
        } else if NSMaxRange(result.selection) <= (before as NSString).length {
            f.setSelectedRange(result.selection)
        }
        editor.bookmark = f.selectedRange()
        editor.applying = false
        if edit != nil, !changed {
            presenter?.fieldSelections.clearInputDetails(id)
            return false
        }
        presenter?.fieldSelections.changed(self)
        f.breakUndoCoalescing()
        if edit != nil { textDidChange(Notification(name: NSText.didChangeNotification, object: f)) }
        else { markdownRestyle(); markdownPublishSelection() }
        f.scrollRangeToVisible(f.selectedRange())
        return true
    }

    @discardableResult func markdownToggleTask(at range: NSRange) -> Bool {
        guard props["markup"] == "markdown", let f = textArea as? TextArea, let editor = f.markup as? MarkupEditor,
              f.isEditable, !disabled, !inert, !f.hasMarkedText(), !editor.applying,
              let storage = f.textStorage, range.location >= 0, range.length > 0, NSMaxRange(range) <= storage.length,
              storage.taskRange(at: range.location) == range,
              let result = MarkupCommands.edit(f.string, selection: NSRange(location: range.location, length: 0), command: "toggleTask", argument: ""),
              let edit = minimalTextEdit(from: f.string, to: result.source) else { return false }
        let wasFirst = f.window?.firstResponder === f
        let prior = wasFirst ? f.selectedRange() : (editor.bookmark ?? f.selectedRange())
        editor.applying = true
        f.breakUndoCoalescing()
        f.undoManager?.beginUndoGrouping()
        editor.carryingFrozenReveal(through: edit, filtered: false) { f.insertText(edit.text, replacementRange: edit.range) }
        f.setSelectedRange(prior)
        f.undoManager?.endUndoGrouping()
        f.undoManager?.setActionName("Toggle Task")
        editor.bookmark = wasFirst ? f.selectedRange() : (editor.bookmark ?? prior)
        editor.applying = false
        f.breakUndoCoalescing()
        textDidChange(Notification(name: NSText.didChangeNotification, object: f))
        return true
    }

    func markdownPublishSelection(force: Bool = false) {
        guard handlers.contains("select"), let f = textArea as? TextArea, let editor = f.markup as? MarkupEditor,
              !editor.applying, !editor.styling, !f.hasMarkedText(),
              let state = MarkupCommands.selection(f.string, range: f.selectedRange(), atoms: AtomHandle.of(markdownAtoms)), force || editor.lastSelectionState != state else { return }
        editor.lastSelectionState = state
        presenter?.session?.selection(node: id, json: state)
    }

    func markdownEditLink() {
        guard props["markup"] == "markdown", let f = textArea as? TextArea, let editor = f.markup as? MarkupEditor, f.isEditable, !f.hasMarkedText(), let window = f.window else { return }
        editor.bookmark = f.selectedRange()
        let alert = NSAlert()
        alert.messageText = "Link URL"
        alert.addButton(withTitle: "Apply Link")
        alert.addButton(withTitle: "Cancel")
        let input = NSTextField(frame: NSRect(x: 0, y: 0, width: 340, height: 24))
        input.stringValue = "https://"
        if let state = MarkupCommands.selection(f.string, range: f.selectedRange()), let data = state.data(using: .utf8),
           let object = try? JSONSerialization.jsonObject(with: data) as? [String: Any], let link = object["link"] as? String, !link.isEmpty { input.stringValue = link }
        alert.accessoryView = input
        alert.window.initialFirstResponder = input
        alert.beginSheetModal(for: window) { [weak self, weak f] response in
            guard let self, let f else { return }
            if response == .alertFirstButtonReturn, !input.stringValue.isEmpty { self.markdownFormat("link", argument: input.stringValue) }
            window.makeFirstResponder(f)
        }
    }
}
#endif
