// @ref LLP 1045 D5, D6 — source replacements through UIKit's own input path.
#if os(iOS) || os(tvOS)
import UIKit
import ExactKit

extension NodeView {
    /// Restyle a Markdown or plain-atom editor's storage for its text and selection.
    func markdownRestyle(selectionMoved: Bool = false) {
        guard usesAtomMarkup, let f = textArea as? TextArea, let t = text, let editor = f.markup as? MarkupEditor, f.markedTextRange == nil else { return }
        var look = MarkupEditor.Look(
            font: { size, weight, family, italic in t.font(size: size, weight: weight, family: family, italic: italic) },
            size: number("font_size", PageFacts.defaultRootFontSize), weight: Int(number("font_weight", 400)), family: Int(number("font_family")),
            italic: (style["font_style"]?.string) == "italic", lineHeight: usedLineHeight, ink: color("text_color", SystemColor.canvasText))
        look.letterSpacing = number("letter_spacing")
        look.secondaryOpacity = UIColor.secondaryLabel.resolvedColor(with: f.traitCollection).cgColor.alpha
        look.accent = carriedAccent ?? f.window?.tintColor ?? .tintColor
        look.atoms = markdownAtoms
        look.atoms.hovered = f.hoveredAtom ?? -1
        look.node = self
        look.paragraphDirs = isMarkdown ? (props["paragraphDirs"] ?? "") : ""
        look.rtl = markdownRTL
        look.alignment = markupAlignment
        if let content = f.textLayoutManager?.textContentManager as? NSTextContentStorage, content.delegate !== editor { content.delegate = editor }
        // A field without the focus shows no block's syntax, while keeping
        // its selection for inline-atom `:checked` styling.
        let selection = f.selectedRange
        let layoutChanged = editor.restyle(f.textStorage, selection: selection, focused: f.isFirstResponder, look: look, undo: f.undoManager, selectionMoved: selectionMoved)
        (f.textContainer as? TextAreaContainer)?.syncRectangularLayout()
        let reveal: NSRange? = editor.pressing ? editor.frozenReveal : (f.isFirstResponder ? selection : nil)
        if updateEditorReveal(reveal, layoutChanged: layoutChanged), style["field_sizing"]?.string == "content" {
            presenter?.session?.remeasureEditor(id)
        }
        f.typingAttributes = editor.typingAttributes(look, caret: selection.location)
        if f.textStorage.length == 0 { f.setNeedsDisplay() }
        DispatchQueue.main.async { [weak f] in f?.atomsChanged() }
    }

    @discardableResult func markdownFormat(_ command: String, argument: String = "", selection override: NSRange? = nil) -> Bool {
        #if os(tvOS)
        // tvOS text views do not edit.
        return false
        #else
        guard props["markup"] == "markdown", let f = textArea as? TextArea, let editor = f.markup as? MarkupEditor, f.isEditable, !disabled,
              f.markedTextRange == nil, !editor.applying else { return false }
        let selection = override ?? (f.isFirstResponder ? f.selectedRange : (editor.bookmark ?? f.selectedRange))
        // Restore native editing ownership after capturing the bookmark:
        // formatting from a link field must register in this editor's undo.
        editor.applying = true
        if !f.isFirstResponder, !f.becomeFirstResponder() { editor.applying = false; return false }
        var source = f.text ?? "", at = selection
        // Return keeps the hidden source the selection holds, as typing does.
        if command == "newline", NSMaxRange(selection) <= f.textStorage.length,
           let kept = editor.newline(over: selection, in: f.textStorage) { (source, at) = kept }
        guard let result = MarkupCommands.edit(source, selection: at, command: command, argument: argument) else { editor.applying = false; return false }
        let before = f.text ?? ""
        let edit = minimalTextEdit(from: before, to: result.source)
        if let edit, presenter?.fieldSelections.replacing.contains(id) != true,
           !TextInputLimit.allows(before, range: edit.range, replacement: edit.text, props: props) {
            editor.applying = false
            presenter?.fieldSelections.clearInputDetails(id)
            return false
        }
        var changed = false
        if let edit {
            let previousReveal = editor.frozenReveal
            f.undoManager?.beginUndoGrouping()
            editor.carryingFrozenReveal(through: edit, filtered: false) {
                f.selectedRange = edit.range
                // insertText uses UIKit's native undo registration, as typing and
                // paste do. Direct mutations of textStorage would not register it.
                f.insertText(edit.text)
            }
            let after = f.text ?? ""
            changed = !after.utf16.elementsEqual(before.utf16)
            if changed {
                if after.utf16.elementsEqual(result.source.utf16) {
                    assert(NSMaxRange(result.selection) <= (after as NSString).length)
                    f.selectedRange = result.selection
                }
            } else {
                editor.restoreFrozenReveal(previousReveal)
            }
            f.undoManager?.endUndoGrouping()
            if changed { f.undoManager?.setActionName(command == "newline" ? "Typing" : "Markdown \(command)") }
        } else if NSMaxRange(result.selection) <= (before as NSString).length {
            f.selectedRange = result.selection
        }
        editor.bookmark = f.selectedRange
        editor.applying = false
        if edit != nil, !changed {
            presenter?.fieldSelections.clearInputDetails(id)
            return false
        }
        presenter?.fieldSelections.changed(self)
        if edit != nil { textViewDidChange(f) }
        else { markdownRestyle(); markdownPublishSelection() }
        f.scrollRangeToVisible(f.selectedRange)
        return true
        #endif
    }

    @discardableResult func markdownToggleTask(at range: NSRange) -> Bool {
        #if os(tvOS)
        return false
        #else
        guard props["markup"] == "markdown", let f = textArea as? TextArea, let editor = f.markup as? MarkupEditor,
              f.isEditable, !disabled, !inert, f.markedTextRange == nil, !editor.applying,
              range.location >= 0, range.length > 0, NSMaxRange(range) <= f.textStorage.length,
              f.textStorage.taskRange(at: range.location) == range,
              let result = MarkupCommands.edit(f.text ?? "", selection: NSRange(location: range.location, length: 0), command: "toggleTask", argument: ""),
              let edit = minimalTextEdit(from: f.text ?? "", to: result.source) else { return false }
        let wasFirst = f.isFirstResponder
        let prior = wasFirst ? f.selectedRange : (editor.bookmark ?? f.selectedRange)
        editor.applying = true
        f.undoManager?.beginUndoGrouping()
        editor.carryingFrozenReveal(through: edit, filtered: false) {
            f.selectedRange = edit.range
            f.insertText(edit.text)
        }
        f.selectedRange = prior
        f.undoManager?.endUndoGrouping()
        f.undoManager?.setActionName("Toggle Task")
        editor.bookmark = wasFirst ? f.selectedRange : (editor.bookmark ?? prior)
        editor.applying = false
        textViewDidChange(f)
        return true
        #endif
    }

    func markdownPublishSelection(force: Bool = false) {
        guard handlers.contains("select"), let f = textArea as? TextArea, let editor = f.markup as? MarkupEditor,
              !editor.applying, !editor.styling, f.markedTextRange == nil,
              let state = MarkupCommands.selection(f.text ?? "", range: f.selectedRange, atoms: AtomHandle.of(markdownAtoms)), force || editor.lastSelectionState != state else { return }
        editor.lastSelectionState = state
        presenter?.session?.selection(node: id, json: state)
    }

    func markdownEditLink() {
        #if !os(tvOS)
        guard props["markup"] == "markdown", let f = textArea as? TextArea, let editor = f.markup as? MarkupEditor, f.isEditable, f.markedTextRange == nil,
              var controller = f.window?.rootViewController else { return }
        while let presented = controller.presentedViewController { controller = presented }
        editor.bookmark = f.selectedRange
        let alert = UIAlertController(title: "Link URL", message: nil, preferredStyle: .alert)
        var existing = "https://"
        if let state = MarkupCommands.selection(f.text ?? "", range: f.selectedRange), let data = state.data(using: .utf8),
           let object = try? JSONSerialization.jsonObject(with: data) as? [String: Any], let link = object["link"] as? String, !link.isEmpty { existing = link }
        alert.addTextField { field in
            field.text = existing; field.keyboardType = .URL; field.autocapitalizationType = .none; field.autocorrectionType = .no
        }
        alert.addAction(UIAlertAction(title: "Cancel", style: .cancel) { [weak f] _ in f?.becomeFirstResponder() })
        alert.addAction(UIAlertAction(title: "Apply Link", style: .default) { [weak self, weak f, weak alert] _ in
            guard let self, let f, let url = alert?.textFields?.first?.text, !url.isEmpty else { return }
            self.markdownFormat("link", argument: url)
            f.becomeFirstResponder()
        })
        presenter?.keyboardPrompt = alert.textFields?.first
        controller.present(alert, animated: true)
        #endif
    }

    func markdownMenu(_ textView: UITextView, editMenuForTextIn range: NSRange, suggestedActions: [UIMenuElement]) -> UIMenu? {
        guard let f = textView as? TextArea, (f.markup is MarkupEditor) else { return nil }
        guard isMarkdown else {
            guard range.length > 0 else { return nil }
            return UIMenu(children: suggestedActions + [UIAction(title: "Copy Plain Text") { [weak f] _ in f?.copyPlainText() }])
        }
        var actions: [UIMenuElement] = []
        #if !os(tvOS)
        if f.isEditable, f.markedTextRange == nil {
            for (title, command) in [("Bold", "bold"), ("Italic", "italic"), ("Code", "code"), ("Strikethrough", "strike")] {
                actions.append(UIAction(title: title) { [weak self] _ in self?.markdownFormat(command) })
            }
            actions.append(UIAction(title: "Link…") { [weak self] _ in self?.markdownEditLink() })
        }
        #endif
        if range.length > 0 { actions.append(UIAction(title: "Copy Plain Text") { [weak f] _ in f?.copyPlainText() }) }
        return UIMenu(children: suggestedActions + [UIMenu(title: "Markdown", children: actions)])
    }
}
#endif
