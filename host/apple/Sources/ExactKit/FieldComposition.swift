// @ref LLP 1115.000 §5 (ruling 6, 2026-10-12) and LLP 1045 D5: what an app
// hears of a field or a text area while an input method composes in it
// (Japanese kana before its kanji, pinyin, a Korean syllable), and what the
// app's value does to a composition. The same on macOS and iOS.
//
// **What the app hears.** One `input` for each change of the editor's text,
// with the text the input method has marked in the value, as it happens:
// "に", "にほ", "にほん", then "日本" when the candidate replaces it. What
// changes no text is not heard: the caret or the clause moving inside what
// is marked, the commit of what is marked as it stands, and the steps a
// platform takes to do either (UIKit's text view says its text changed as a
// composition starts, before it has). A composition that is cancelled is
// heard, since its text goes.
// `change` is still the commit of editing (focus leaving or Return in a
// single line). InputEvent.isComposing identifies marked-text edits; their
// beforeinput is noncancelable. Plain text `input` (`type` absent or `text`,
// `search`, `email`, `url`, `tel`) and plain `textarea` (no `markup`) also
// deliver `compositionstart` (ABI kind 74) when marked text opens a session
// and `compositionend` (ABI kind 75) once on commit or cancellation, after
// any `input` the commit causes and before any held rewrite lands or any
// later `beforeinput`, `input`, `key`, `change` or `blur` runs (#2787).
//
// **What the app's value does.** It never ends a composition. A commit that
// sets the value the editor already shows changes nothing in it: the
// composition and the selection stand. One that sets a different value while
// text is marked is held (`pendingValue`, the last one written; one equal to
// the editor's text takes its place with nothing), and when the composition
// ends, committed or cancelled, the app is first told the text if it
// changed and then what is still held is written, if it is not the text.
// An action that rewrites what it hears (upper-cases it, strips spaces, formats
// a number) would otherwise end one at its first keystroke, and nobody
// could type Japanese or Chinese in that field. Its rewrite shows a moment
// later instead. Nothing marked, a value is written at once.
import Foundation
#if os(macOS)
import AppKit
#else
import UIKit
#endif

struct CompositionSession {
    let node: ObjectIdentifier
    /// While true, `writeValue` holds differing controlled `value` writes in `pendingValue`
    /// so a rewrite triggered by the committing `input` lands after `compositionend`.
    var holdsValue = true
    /// Suppresses nested `unmarkText()` auto-completion while `endCompositionForStateChange`
    /// or `endCompositionBeforeBlur` is explicitly finishing this session.
    var suppressingAutoEnd = false
}

extension NodeView {
    /// An unrelated prop update leaves the editor's draft alone. An explicit
    /// value write also covers reconciliation after the field's own input.
    func fieldValueWrite(set: [String: String], clear: [String]) -> String? {
        guard let value = set["value"] ?? (clear.contains("value") ? "" : nil) else { return nil }
        assert(value.utf16.elementsEqual((props["value"] ?? "").utf16))
        return value
    }

    var fieldIsTextEntry: Bool {
        TextInputLimit.isTextEntry(props)
    }

    /// Plain text `input` (`type` absent or `text`, `search`, `email`, `url`, `tel`)
    /// or plain `textarea` (without `markup="markdown"`).
    package var supportsCompositionEvents: Bool {
        if props["emojiPicker"] == "true" { return false }
        if kind == "textarea" { return props["markup"] != "markdown" }
        guard kind == "input" else { return false }
        switch props["type"]?.lowercased() {
        case nil, "", "text", "search", "email", "url", "tel": return true
        default: return false
        }
    }

    package var hearsComposition: Bool {
        supportsCompositionEvents && (handlers.contains("compositionstart") || handlers.contains("compositionend"))
    }

    var compositionAllowedByProps: Bool {
        supportsCompositionEvents && !disabled && !inert && props["editable"] != "false"
    }

    var isFieldFocused: Bool {
        #if os(macOS)
        if kind == "textarea" {
            return !isLeavingFocus && textArea != nil && textArea?.window?.firstResponder === textArea
        }
        if kind == "input" {
            return editingEditor != nil && field?.window?.firstResponder === editingEditor
        }
        return false
        #else
        if kind == "textarea" { return textArea?.isFirstResponder == true }
        if kind == "input" { return selectionField?.isFirstResponder == true }
        return false
        #endif
    }

    var canCompose: Bool { compositionAllowedByProps && isFieldFocused }

    /// The editor's text is now `value`, marked text and all. The app is
    /// told when that is not the text it knows: what it was last told
    /// (`toldText`), or the value it last set, compared as UTF-16 units.
    package func typedText(_ value: String) {
        if value.utf16.elementsEqual((toldText ?? props["value"] ?? "").utf16) { return }
        toldText = value
        presenter?.typed(id, value, input: handlers.contains("input"))
    }

    func flushHeldValueAfterComposition() {
        #if os(macOS)
        if let editor = textArea ?? editingEditor {
            applyHeldValue(to: editor)
        } else if let f = field, let held = pendingValue {
            pendingValue = nil
            if f.stringValue != held { f.stringValue = held; toldText = nil }
        }
        #else
        if let f = field, f.markedTextRange == nil, let held = pendingValue {
            writeValue(held, into: f, heldFilter: pendingFiltered)
        } else if let t = textArea, t.markedTextRange == nil, let held = pendingValue {
            writeValue(held, into: t, heldFilter: pendingFiltered)
        }
        #if os(iOS)
        headerSearch?.flushHeldValue()
        #endif
        #endif
    }

    func discardMarkedTextForCompositionEnd() {
        #if os(macOS)
        if let editor = textArea ?? (field?.currentEditor() as? NSTextView), editor.hasMarkedText() {
            let writing = writingValue
            writingValue = true
            editor.inputContext?.discardMarkedText()
            if editor.hasMarkedText() { editor.unmarkText() }
            writingValue = writing
        }
        #else
        if let f = selectionField, f.markedTextRange != nil {
            f.unmarkText()
        } else if let t = textArea, t.markedTextRange != nil {
            t.unmarkText()
        }
        #endif
    }

    /// Ends an active composition session when props disable, make read-only,
    /// mark inert, or change field type/markup, delivering `compositionend`
    /// before any value write or native focus loss.
    func endCompositionForStateChange(incomingValue: Bool) {
        guard let fields = presenter?.fieldSelections, fields.isComposing(self) else { return }
        let value = fieldText
        fields.setCompositionSuppressingAutoEnd(self)
        discardMarkedTextForCompositionEnd()
        fields.finishComposition(self, value: value)
        if !incomingValue { flushHeldValueAfterComposition() }
    }

    /// Finishes an open composition session once marked text has cleared, then
    /// lands any controlled `value` held during the composition.
    package func finishCompositionIfEnded(text: String) {
        guard let fields = presenter?.fieldSelections, fields.isComposing(self),
              !fields.isSuppressingAutoEnd(self) else { return }
        #if os(macOS)
        guard !writingValue else { return }
        #endif
        fields.finishComposition(self, value: text)
        flushHeldValueAfterComposition()
    }

    #if os(iOS) || os(tvOS)
    /// Ends a composition when marked text cleared silently without changing
    /// the editor's text, so a mid-edit selection callback never fires
    /// `compositionend` ahead of the committing `input`.
    package func finishSilentUnmark(text: String) {
        guard presenter?.fieldSelections.editing.contains(id) != true,
              text.utf16.elementsEqual((toldText ?? props["value"] ?? "").utf16) else { return }
        finishCompositionIfEnded(text: text)
    }
    #endif
}

extension FieldSelections {
    package func isComposing(_ node: NodeView) -> Bool {
        compositionSessions[node.id]?.node == ObjectIdentifier(node)
    }

    package func holdsCompositionValue(_ node: NodeView) -> Bool {
        compositionSessions[node.id].map { $0.node == ObjectIdentifier(node) && $0.holdsValue } ?? false
    }

    func isSuppressingAutoEnd(_ node: NodeView) -> Bool {
        compositionSessions[node.id].map { $0.node == ObjectIdentifier(node) && $0.suppressingAutoEnd } ?? false
    }

    func setCompositionSuppressingAutoEnd(_ node: NodeView) {
        guard compositionSessions[node.id]?.node == ObjectIdentifier(node) else { return }
        compositionSessions[node.id]?.suppressingAutoEnd = true
    }

    /// Opens a composition session before the first marked text enters `node`.
    /// Returns false when `compositionstart` disabled, made read-only, blurred,
    /// or removed the field so the caller aborts the marked-text edit.
    @discardableResult
    package func beginComposition(_ node: NodeView?, value explicitValue: String? = nil) -> Bool {
        guard let node else { return true }
        if isComposing(node) {
            // If marked text cleared silently before a back-to-back start, flush the
            // prior session's end first and verify the field can still compose.
            if !node.fieldComposing {
                finishComposition(node, value: node.fieldText)
                node.flushHeldValueAfterComposition()
                guard presenter.views[node.id] === node, node.canCompose else { return false }
            } else {
                return true
            }
        }
        guard node.hearsComposition else { return true }
        guard presenter.views[node.id] === node, node.canCompose else { return false }
        let startValue = explicitValue ?? node.fieldText
        compositionSessions[node.id] = CompositionSession(node: ObjectIdentifier(node))
        if node.handlers.contains("compositionstart") { onCompositionStart?(node.id, startValue) }
        guard presenter.views[node.id] === node else {
            retireComposition(node)
            return false
        }
        guard isComposing(node) else { return false }
        if !node.canCompose {
            finishComposition(node, value: startValue)
            node.flushHeldValueAfterComposition()
            return false
        }
        #if os(iOS) || os(tvOS)
        syncCompositionObserver()
        #endif
        return true
    }

    /// Delivers `compositionend` once for an open session on a live field.
    /// Clears the session before dispatching so re-entrant blur/disable/value
    /// writes cannot double-fire or hold writes made by the `compositionend` handler.
    package func finishComposition(_ node: NodeView, value: String) {
        guard compositionSessions[node.id]?.node == ObjectIdentifier(node) else { return }
        compositionSessions[node.id] = nil
        #if os(iOS) || os(tvOS)
        syncCompositionObserver()
        #endif
        guard presenter.views[node.id] === node else { return }
        if node.handlers.contains("compositionend") { onCompositionEnd?(node.id, value) }
    }

    /// Drops an open session without delivering `compositionend` (field removed/forgotten).
    package func retireComposition(_ node: NodeView) {
        if compositionSessions[node.id]?.node == ObjectIdentifier(node) {
            compositionSessions[node.id] = nil
        }
        #if os(iOS) || os(tvOS)
        syncCompositionObserver()
        #endif
    }

    /// Flushes any open session whose marked text already cleared before a later
    /// non-composing `beforeinput`, `key`, or run-loop idle point. Returns true
    /// when a session ended so the caller can recheck that `node` still stands.
    @discardableResult
    func flushEndedCompositionIfUnmarked(_ node: NodeView) -> Bool {
        guard isComposing(node), !isSuppressingAutoEnd(node), !node.fieldComposing else { return false }
        #if os(macOS)
        guard !node.writingValue else { return false }
        #endif
        finishComposition(node, value: node.fieldText)
        node.flushHeldValueAfterComposition()
        return true
    }

    /// Ends an open session ahead of `change` and `blur` when focus leaves a composing field.
    package func endCompositionBeforeBlur(_ node: NodeView, value: String? = nil) {
        guard isComposing(node) else { return }
        guard presenter.views[node.id] === node else { retireComposition(node); return }
        let endValue = value ?? node.fieldText
        setCompositionSuppressingAutoEnd(node)
        node.discardMarkedTextForCompositionEnd()
        finishComposition(node, value: endValue)
        node.flushHeldValueAfterComposition()
    }

    #if os(iOS) || os(tvOS)
    /// Watches the main run loop only while at least one composition session is open,
    /// catching silent `unmarkText` commits inside UIKit's `UIFieldEditor` or `UISearchTextField`.
    func syncCompositionObserver() {
        if compositionSessions.isEmpty {
            if let compositionObserver { CFRunLoopObserverInvalidate(compositionObserver) }
            compositionObserver = nil
            return
        }
        guard compositionObserver == nil else { return }
        let activities = CFRunLoopActivity.beforeWaiting.rawValue | CFRunLoopActivity.exit.rawValue
        let observer = CFRunLoopObserverCreateWithHandler(nil, activities, true, 0) { [weak self] _, _ in
            MainActor.assumeIsolated { self?.reconcileUnmarkedCompositions() }
        }
        compositionObserver = observer
        CFRunLoopAddObserver(CFRunLoopGetMain(), observer, .commonModes)
    }

    private func reconcileUnmarkedCompositions() {
        guard !compositionSessions.isEmpty else { syncCompositionObserver(); return }
        for (id, session) in compositionSessions {
            guard !session.suppressingAutoEnd else { continue }
            guard let node = presenter.views[id], ObjectIdentifier(node) == session.node else {
                compositionSessions[id] = nil
                continue
            }
            if !node.fieldComposing {
                if !node.disabled { node.typedText(node.fieldText) }
                finishComposition(node, value: node.fieldText)
                node.flushHeldValueAfterComposition()
            }
        }
        syncCompositionObserver()
    }
    #endif
}
