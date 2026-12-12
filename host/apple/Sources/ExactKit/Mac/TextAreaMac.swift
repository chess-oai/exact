// Contract textarea: native multiline editing, with the same change seam as input.
#if os(macOS)
import AppKit

package final class TextArea: NSTextView {
    // Each editor owns its native undo history. An authoritative external
    // source update can reset this editor without clearing another field's
    // actions from a window-wide manager.
    private lazy var textUndo = NativeTextUndo(before: { [weak self] in
        self?.markup?.applying = true
    }, after: { [weak self] in
        guard let self else { return }
        if let editor = markup {
            editor.applying = false
            editor.bookmark = selectedRange()
        }
        owner?.textDidChange(Notification(name: NSText.didChangeNotification, object: self))
    })
    package override var undoManager: UndoManager? { textUndo.manager }

    weak var owner: NodeView?
    package var markup: MarkdownEditing? {
        didSet { (textContainer as? TextAreaContainer)?.markup = markup }
    }
    /// A plain textarea's painted decorations (LLP 1114.007).
    var decorations: FieldDecorations?
    var nativeOrigin: NSPoint?
    /// An edit is under way: the selection it moves is the edit's, not the
    /// person's, and stays where the edit puts it (`MarkupHidden.swift`).
    var changingText = false
    /// The host is moving the caret across a hidden link destination.
    var placingCaret = false
    /// A selection the app sets is going in (`NodeView.showSelection`): it
    /// is no press's, whatever `pressing` says.
    var settingScriptSelection = false
    var backwardRange: NSRange?
    /// The app set the selection during the press (a select on focus): the
    /// press's end keeps it where the app put it.
    var scriptedDuringPress = false
    /// Text was edited during the press: release must not reposition the caret
    /// left by typing or editing.
    var editedDuringPress = false
    /// A keyboard command is currently running (`keyDown`/`doCommand`).
    var handlingKey = false
    /// The most recent selection move during the active press came from a
    /// keyboard command rather than pointer placement: release preserves it.
    var keyMovedDuringPress = false
    /// A multi-edit Markdown rewrite already passed `TextInputLimit` as a whole.
    var applyingRewrite = false
    /// Directional deletion intent of the active command, if any.
    private var pendingDeleteIntent: MarkupEditIntent = .replace
    /// The field holds the focus. The window names its next first responder
    /// only after `resignFirstResponder` returns.
    package private(set) var focused = false
    /// An input method is marking text: its edit stays the platform's.
    var markingText = false
    /// The source's length at the last selection change: a change that
    /// comes with a new length is an edit's.
    var markupLength = 0
    /// Its inline atoms' and task checkboxes' accessibility elements, which the field's host lists
    /// after the field, and the window and colour changes their attachments are drawn again for.
    var atomElements: [AtomElement] = []
    var hasAtoms = false
    var taskElements: [TaskElement] = []
    var atomLook: (window: ObjectIdentifier?, tokens: [NSObjectProtocol]) = (nil, [])
    /// Where the atom under the pointer starts, and the tracking that finds it, while a kind has `:hover` paint.
    package var hoveredAtom: Int?
    var atomHover: (AnyObject, NSTrackingArea)?
    // A pill or task box is its element where assistive technology points (`atomElement(atScreen:)`).
    package override func accessibilityHitTest(_ point: NSPoint) -> Any? {
        guard owner?.held != true else { return nil }
        return atomElement(atScreen: point) ?? super.accessibilityHitTest(point)
    }
    // A press on a pill or task box goes to `AtomCatcher`; the arrow over one, as over a token.
    package override func hitTest(_ point: NSPoint) -> NSView? {
        guard owner?.held != true else { return nil }
        return atomHit(point) ?? super.hitTest(point)
    }
    package override var acceptsFirstResponder: Bool {
        guard owner?.held != true else { return false }
        return super.acceptsFirstResponder
    }
    package override var canBecomeKeyView: Bool {
        guard owner?.held != true else { return false }
        return super.canBecomeKeyView
    }
    package override func resetCursorRects() { super.resetCursorRects(); addAtomCursorRects() }
    // Attachments are pictures drawn for one appearance: drawn again for another.
    package override func viewDidChangeEffectiveAppearance() { super.viewDidChangeEffectiveAppearance(); if markup != nil { owner?.restyleMarkup() } }
    package override func viewDidMoveToWindow() {
        clicked = nil
        if window == nil { flushDeferredBlur() }
        super.viewDidMoveToWindow()
        observeAtomLook(hasAtoms || !taskElements.isEmpty)
    }
    // A new width rewraps the text: attachment frames, tooltips and cursor rectangles follow.
    package override func setFrameSize(_ size: NSSize) {
        let rewraps = size.width != frame.width
        super.setFrameSize(size)
        if rewraps, hasAtoms || !taskElements.isEmpty { atomsChanged() }
    }
    // Typed text never takes a link's, atom's or task's marks from the character before the caret.
    package override var typingAttributes: [NSAttributedString.Key: Any] {
        get { super.typingAttributes }
        set { var shown = newValue; shown[.markupHidden] = nil; shown[.markupOpener] = nil; shown[.markupAtom] = nil; shown[.markupTask] = nil; super.typingAttributes = shown }
    }
    // AppKit asks the first responder for the mask: the native bezel's
    // scroll view, or the bare node's whole authored box.
    package override var focusRingMaskBounds: NSRect {
        guard let owner else { return super.focusRingMaskBounds }
        if !owner.isNativeTextControl { return convert(owner.focusRingMaskBounds, from: owner) }
        guard let scroll = owner.textAreaScroll else { return uncovered(super.focusRingMaskBounds) }
        let mask = scroll.focusRingMaskBounds
        return mask.isEmpty ? .zero : convert(mask, from: scroll)
    }
    package override func drawFocusRingMask() {
        guard let owner else { super.drawFocusRingMask(); return }
        let mask: NSView
        if owner.isNativeTextControl {
            guard let scroll = owner.textAreaScroll else { return }
            mask = scroll
        } else { mask = owner }
        NSGraphicsContext.saveGraphicsState()
        let origin = convert(NSPoint.zero, from: mask)
        let transform = AffineTransform(translationByX: origin.x, byY: origin.y)
        (transform as NSAffineTransform).concat()
        mask.drawFocusRingMask()
        NSGraphicsContext.restoreGraphicsState()
    }
    package override var textContainerOrigin: NSPoint { nativeOrigin ?? super.textContainerOrigin }
    private var mappingMouse = false
    package override func convert(_ point: NSPoint, from view: NSView?) -> NSPoint {
        spaceConverted(point, from: view, owner: owner, mapping: mappingMouse) { super.convert($0, from: $1) }
    }
    // A press reaches the node and its ancestors as a web textarea's does
    // (`tracksPointer`); the selection is AppKit's tracking.
    package override func mouseDown(with event: NSEvent) {
        // A press the editor does not track is the node's, whose up comes later: no caret, no reveal.
        if let owner, owner.pressesUntracked(self, event) { return }
        let tracked = markup == nil ? event : landing(event)
        pressGeneration &+= 1
        inMouseDown = true
        if markup?.pressing == false { scriptedDuringPress = false; editedDuringPress = false; keyMovedDuringPress = false }
        markup?.pressing = true
        defer {
            inMouseDown = false
            if markup != nil { pressEnded(event) }
        }
        let track = {
            let prev = self.mappingMouse; self.mappingMouse = true; defer { self.mappingMouse = prev }
            super.mouseDown(with: tracked)
        }
        guard let owner else { return track() }
        guard let fields = owner.presenter?.fieldSelections else { return owner.tracksPointer(event, track) }
        fields.pressing(owner, event) { owner.tracksPointer(event, track) }
    }
    /// The character a single click was on, where it was drawn as the click
    /// ended (before the restyle that showed its block's syntax), and its
    /// event timestamp and window number so stale clicks never warp later ones.
    private var clicked: (character: Int, drawn: NSPoint, timestamp: TimeInterval, windowNumber: Int)?
    func clearClicked() { clicked = nil }
    /// `event` where it lands on what the click before it was on, for a
    /// press that makes that click a double or triple one: the click's end
    /// showed its block's syntax, which moved the text under the pointer.
    func landing(_ event: NSEvent) -> NSEvent {
        guard event.clickCount > 1, let clicked,
              event.windowNumber == clicked.windowNumber,
              event.timestamp >= clicked.timestamp,
              event.timestamp - clicked.timestamp <= NSEvent.doubleClickInterval * TimeInterval(event.clickCount - 1),
              let now = drawnOrigin(clicked.character), now != clicked.drawn else { return event }
        let at: NSPoint
        if let owner, owner.usesSpacePointerMap(for: self) {
            let flat = owner.convert(owner.local(event.locationInWindow), to: nil)
            at = owner.drawnPoint(owner.convert(NSPoint(x: flat.x + now.x - clicked.drawn.x, y: flat.y + now.y - clicked.drawn.y), from: nil))
        } else {
            at = NSPoint(x: event.locationInWindow.x + now.x - clicked.drawn.x, y: event.locationInWindow.y + now.y - clicked.drawn.y)
        }
        return NSEvent.mouseEvent(with: event.type, location: at, modifierFlags: event.modifierFlags, timestamp: event.timestamp,
                                  windowNumber: event.windowNumber, context: nil, eventNumber: event.eventNumber,
                                  clickCount: event.clickCount, pressure: event.pressure) ?? event
    }
    /// The end of the press `event` began: its block's syntax shows.
    func pressEnded(_ event: NSEvent) {
        if event.clickCount == 1 {
            let at = owner?.flatWindowPoint(for: event.locationInWindow, in: self) ?? event.locationInWindow
            let character = window.map { characterIndex(for: $0.convertPoint(toScreen: at)) } ?? NSNotFound
            clicked = drawnOrigin(character).map { (character, $0, event.timestamp, event.windowNumber) }
        }
        let scripted = scriptedDuringPress, edited = editedDuringPress, keyMoved = keyMovedDuringPress
        scriptedDuringPress = false
        editedDuringPress = false
        keyMovedDuringPress = false
        if !scripted, !edited, !keyMoved, let markup, focused, !hasMarkedText(), let storage = textStorage {
            let live = selectedRange()
            let placed = markup.place(live, from: nil, in: storage, press: true)
            if placed != live {
                placingCaret = true
                setSelectedRange(placed)
                placingCaret = false
            }
        }
        markup?.pressing = false
        owner?.restyleMarkup(selectionMoved: true)
        owner?.presenter?.flushDeferredBlurs()
    }
    /// The screen origin of the character at `p` as it is drawn.
    private func drawnOrigin(_ p: Int) -> NSPoint? {
        guard p != NSNotFound, p < (string as NSString).length else { return nil }
        return firstRect(forCharacterRange: NSRange(location: p, length: 1), actualRange: nil).origin
    }
    // The agent's window is never key: its every click counts, as at a node (`NodeView.everyClickCounts`).
    package override func acceptsFirstMouse(for event: NSEvent?) -> Bool { NodeView.countsFirstMouse(event) || super.acceptsFirstMouse(for: event) }

    // The ARIA states AppKit has no property for (`NodeView.ariaAttribute`).
    package override func accessibilityAttributeNames() -> [NSAccessibility.Attribute] {
        super.accessibilityAttributeNames() + NodeView.ariaAttributes.filter { owner?.ariaAttribute($0) != nil }.map { .init(rawValue: $0) }
    }
    package override func accessibilityAttributeValue(_ attribute: NSAccessibility.Attribute) -> Any? {
        if attribute == .value, markup != nil { return accessibilityValue() }
        return owner?.ariaAttribute(attribute.rawValue) ?? super.accessibilityAttributeValue(attribute)
    }
    // VoiceOver reads the text without hidden link destinations (LLP 1045
    // D1); its ranges stay source ranges, as the selection's are.
    package override func accessibilityValue() -> String? {
        guard markup != nil, let storage = textStorage else { return super.accessibilityValue() }
        return storage.shownText(in: NSRange(location: 0, length: storage.length))
    }
    package override func accessibilityString(for range: NSRange) -> String? {
        guard markup != nil, let storage = textStorage, NSMaxRange(range) <= storage.length else { return super.accessibilityString(for: range) }
        return storage.shownText(in: range)
    }
    package override func accessibilitySelectedText() -> String? {
        guard markup != nil, let storage = textStorage, NSMaxRange(selectedRange()) <= storage.length else { return super.accessibilitySelectedText() }
        return storage.shownText(in: selectedRange())
    }
    package override func accessibilityAttributedString(for range: NSRange) -> NSAttributedString? {
        let full = super.accessibilityAttributedString(for: range)
        guard markup != nil, let storage = textStorage, let full, full.length == range.length, NSMaxRange(range) <= storage.length,
              storage.hidesSource(in: range) else { return full }
        let shown = NSMutableAttributedString(attributedString: full)
        // Hidden runs read as nothing, an atom as its name (LLP 1045.000 D8).
        storage.enumerateAttributes(in: range, options: .reverse) { attributes, run, _ in
            let local = NSRange(location: run.location - range.location, length: run.length)
            if let atom = attributes[.markupAtom] as? MarkupAtom {
                let label = storage.atomRange(at: run.location)?.location == run.location ? atom.spokenName : ""
                shown.replaceCharacters(in: local, with: label)
            } else if attributes[.markupHidden] != nil || attributes[.markupTask] != nil { shown.deleteCharacters(in: local) }
        }
        return shown
    }

    package override func resignFirstResponder() -> Bool {
        if let markup, !hasMarkedText() { markup.bookmark = selectedRange() }
        let ok = super.resignFirstResponder()
        if ok { noteFocusRingMaskChanged(); owner?.textAreaScroll?.noteFocusRingMaskChanged() }
        if ok {
            focused = false
            clicked = nil
            scriptedDuringPress = false
            editedDuringPress = false
            keyMovedDuringPress = false
            if let markup {
                if shouldDeferBlurRestyle {
                    deferBlurRestyle()
                } else {
                    clearDeferredBlur()
                    pressGeneration &+= 1
                    markup.pressing = false
                    owner?.restyleMarkup()
                }
            }
        }
        return ok
    }
    /// Monotonic counter of presses started on this field so an undelivered
    /// earlier focus click's async turn cannot end a newer press.
    private var pressGeneration: UInt64 = 0
    /// Whether `mouseDown(with:)` is currently tracking a press on this field.
    var inMouseDown = false
    /// Blur restyle/reflow is held while a press elsewhere in the window runs.
    private var deferredBlur = false
    /// Whether a press elsewhere in this window is being dispatched so blur
    /// reflow must wait until release instead of shifting the clicked target.
    /// AppKit's current event is the press's down or, once it moves, a drag
    /// (`Presenter.hasActivePress`); a drag's point is not where its press began.
    private var shouldDeferBlurRestyle: Bool {
        if let presenter = owner?.presenter {
            let chain = presenter.mouseChain
            if chain.early != nil || chain.earlyArea != nil || chain.tracked != nil || presenter.pointerHolds { return true }
        }
        guard let event = NSApp.currentEvent, event.window === window else { return false }
        if event.type == .leftMouseDragged { return true }
        return event.type == .leftMouseDown && !isMousePoint(convert(owner?.flatWindowPoint(for: event.locationInWindow, in: self) ?? event.locationInWindow, from: nil), in: visibleRect)
    }
    private func deferBlurRestyle() {
        guard let markup else { return }
        deferredBlur = true
        pressGeneration &+= 1
        let generation = pressGeneration
        markup.pressing = true
        owner?.presenter?.mouseChain.deferredBlurs.add(self)
        DispatchQueue.main.async { [weak self] in
            guard let self, deferredBlur, pressGeneration == generation else { return }
            if let presenter = owner?.presenter {
                if presenter.hasActivePress(in: window, excluding: self) { return }
            } else if let first = window?.firstResponder as? TextArea, first !== self,
                      first.inMouseDown || first.markup?.pressing == true {
                return
            }
            flushDeferredBlur()
        }
    }
    func flushDeferredBlur() {
        guard deferredBlur else { return }
        clearDeferredBlur()
        guard !focused, let markup else { return }
        pressGeneration &+= 1
        markup.pressing = false
        owner?.restyleMarkup()
    }
    func clearDeferredBlur() {
        deferredBlur = false
        owner?.presenter?.mouseChain.deferredBlurs.remove(self)
    }
    /// The window monitor is about to dispatch `pointerdown` for a press on
    /// this field, before AppKit focuses or hit-tests it: freeze syntax reveal
    /// so a `pointerdown` handler cannot shift text under the pointer.
    func earlyPressBegan() {
        guard let markup else { return }
        clearDeferredBlur()
        pressGeneration &+= 1
        if !markup.pressing { scriptedDuringPress = false; editedDuringPress = false; keyMovedDuringPress = false }
        markup.pressing = true
    }
    /// An early press ended without reaching `mouseDown` (prevented, cancelled,
    /// or released before tracking began): thaw syntax reveal and restyle.
    func earlyPressEnded() {
        guard !inMouseDown, !deferredBlur, let markup, markup.pressing else { return }
        pressGeneration &+= 1
        scriptedDuringPress = false
        editedDuringPress = false
        keyMovedDuringPress = false
        markup.pressing = false
        owner?.restyleMarkup(selectionMoved: true)
        owner?.presenter?.flushDeferredBlurs()
    }
    /// A press focused the field and goes on in its `mouseDown`. AppKit may
    /// focus the field with a first click it does not deliver (one into a
    /// window that is not key, when `acceptsFirstMouse` is false, or a click on
    /// an inline atom pill): if `mouseDown` is not tracking it by the next turn,
    /// the press ends.
    func focusedByPress() {
        clicked = nil
        pressGeneration &+= 1
        let generation = pressGeneration
        scriptedDuringPress = false
        editedDuringPress = false
        keyMovedDuringPress = false
        markup?.pressing = true
        DispatchQueue.main.async { [weak self] in
            guard let self, pressGeneration == generation, !inMouseDown, !deferredBlur, markup?.pressing == true else { return }
            scriptedDuringPress = false
            editedDuringPress = false
            keyMovedDuringPress = false
            markup?.pressing = false
            owner?.restyleMarkup(selectionMoved: true)
            owner?.presenter?.flushDeferredBlurs()
        }
    }
    /// The current event if it is a press in the field.
    private var pressHere: NSEvent? {
        guard let event = NSApp.currentEvent, event.type == .leftMouseDown, event.window === window,
              isMousePoint(convert(owner?.flatWindowPoint(for: event.locationInWindow, in: self) ?? event.locationInWindow, from: nil), in: visibleRect) else { return nil }
        return event
    }
    /// `focus` as the web fires it: when the editor takes the focus, not at
    /// its first edit (`textDidBeginEditing`; jukebox F23). `blur` is
    /// `textDidEndEditing`, which AppKit posts whenever the focus leaves.
    package override func becomeFirstResponder() -> Bool {
        let ok = super.becomeFirstResponder()
        if ok {
            if deferredBlur {
                clearDeferredBlur()
                if !inMouseDown, owner?.presenter?.mouseChain.earlyArea !== self { markup?.pressing = false }
            }
            focused = true
            // The press goes on in `mouseDown`, after the selection below.
            if markup != nil {
                if inMouseDown || markup?.pressing == true { clicked = nil }
                else if pressHere != nil { focusedByPress() }
                else { owner?.restyleMarkup() }
            }
        }
        // A selection a script set while it had no focus (x2apps codeedit #2).
        if ok, let owner { owner.presenter?.fieldSelections.focused(owner) }
        if ok { owner?.showFieldFocus(true) }
        if ok { noteFocusRingMaskChanged(); owner?.textAreaScroll?.noteFocusRingMaskChanged() }
        if ok, let owner { owner.presenter?.focus(owner.id) }
        return ok
    }

    private func withDeleteIntent(_ intent: MarkupEditIntent, _ body: () -> Void) {
        let old = pendingDeleteIntent
        pendingDeleteIntent = intent
        defer { pendingDeleteIntent = old }
        body()
    }
    package override func keyDown(with event: NSEvent) {
        let wasKey = handlingKey
        handlingKey = true
        defer { handlingKey = wasKey }
        super.keyDown(with: event)
    }
    package override func deleteBackward(_ sender: Any?) {
        let wasKey = handlingKey
        handlingKey = true
        defer { handlingKey = wasKey }
        withDeleteIntent(.deleteBackward) { super.deleteBackward(sender) }
    }
    package override func deleteForward(_ sender: Any?) {
        let wasKey = handlingKey
        handlingKey = true
        defer { handlingKey = wasKey }
        withDeleteIntent(.deleteForward) { super.deleteForward(sender) }
    }
    package override func doCommand(by selector: Selector) {
        owner?.presenter?.flushKeyViewLoop()
        let types = ["deleteBackward:": "deleteContentBackward", "deleteForward:": "deleteContentForward", "deleteWordBackward:": "deleteWordBackward", "deleteWordForward:": "deleteWordForward", "deleteToBeginningOfLine:": "deleteSoftLineBackward", "deleteToEndOfLine:": "deleteSoftLineForward", "deleteToBeginningOfParagraph:": "deleteHardLineBackward", "deleteToEndOfParagraph:": "deleteHardLineForward"]
        let name = NSStringFromSelector(selector)
        crossHidden(backward: Self.backwardSteps.contains(name), forward: Self.forwardSteps.contains(name))
        let intent: MarkupEditIntent = Self.backwardDeletes.contains(name) ? .deleteBackward
            : Self.forwardDeletes.contains(name) ? .deleteForward : .replace
        let wasKey = handlingKey
        handlingKey = true
        defer { handlingKey = wasKey }
        withDeleteIntent(intent) {
            if let type = types[name], let fields = owner?.presenter?.fieldSelections {
                fields.withIntent(owner, type) { super.doCommand(by: selector) }
            } else { super.doCommand(by: selector) }
        }
    }
    private static let backwardDeletes: Set = ["deleteBackward:", "deleteWordBackward:", "deleteBackwardByDecomposingPreviousCharacter:",
                                               "deleteToBeginningOfLine:", "deleteToBeginningOfParagraph:"]
    private static let forwardDeletes: Set = ["deleteForward:", "deleteWordForward:", "deleteToEndOfLine:", "deleteToEndOfParagraph:"]
    private static let backwardSteps: Set = Set(["moveLeft:", "moveBackward:", "moveWordLeft:", "moveWordBackward:"]).union(backwardDeletes)
    private static let forwardSteps: Set = Set(["moveRight:", "moveForward:", "moveWordRight:", "moveWordForward:"]).union(forwardDeletes)
    /// A caret at a hidden link destination's edge steps, or deletes, from
    /// its other edge, so the step is over visible text (LLP 1045 D5).
    private func crossHidden(backward: Bool, forward: Bool) {
        guard backward || forward, let markup, !hasMarkedText(), let storage = textStorage, selectedRange().length == 0,
              let from = markup.crossing(selectedRange().location, backward: backward, in: storage) else { return }
        placingCaret = true
        defer { placingCaret = false }
        let place = { self.setSelectedRange(NSRange(location: from, length: 0)) }
        if let fields = owner?.presenter?.fieldSelections { fields.quietly(place) } else { place() }
    }
    package override func shouldChangeText(in affectedCharRange: NSRange, replacementString: String?) -> Bool {
        // Asked before `super`, which registers the native edit's undo: the
        // editor's own edit replaces it and registers its own.
        if isEditable, let markup, !markup.applying, !hasMarkedText(), !markingText, let text = replacementString, let storage = textStorage,
           affectedCharRange.location != NSNotFound, NSMaxRange(affectedCharRange) <= storage.length {
            let replacing = { self.owner.map { $0.presenter?.fieldSelections.replacing.contains($0.id) == true } ?? false }
            let initial = markup.rewrite(affectedCharRange, with: text, selection: selectedRange(), intent: pendingDeleteIntent, in: storage)
            if let owner, !replacing() {
                let allowed = initial.map { TextInputLimit.allows(length: storage.length, rewrite: $0, props: owner.props) }
                    ?? TextInputLimit.allows(storage.string, range: affectedCharRange, replacement: text, props: owner.props)
                guard allowed else { return false }
            }
            let before = storage.string
            if let owner, owner.presenter?.fieldSelections.shouldEdit(owner, range: affectedCharRange, replacement: text, marked: false, stands: { [weak self, weak owner] in owner?.textArea === self }) == false {
                return false
            }
            let clearInput = {
                if let owner = self.owner { owner.presenter?.fieldSelections.inputDetails[owner.id] = nil }
            }
            // `beforeinput` may have changed `maxlength`, editability, markup mode,
            // selection, or source UTF-16 units.
            guard isEditable, !hasMarkedText(), !markingText, self.textStorage === storage,
                  owner == nil || owner?.textArea === self,
                  storage.string.utf16.elementsEqual(before.utf16) else {
                clearInput()
                return false
            }
            if let active = self.markup {
                guard !active.applying else {
                    clearInput()
                    return false
                }
                if let rewrite = active.rewrite(affectedCharRange, with: text, selection: selectedRange(), intent: pendingDeleteIntent, in: storage) {
                    if let owner, !replacing(), !TextInputLimit.allows(length: storage.length, rewrite: rewrite, props: owner.props) {
                        clearInput()
                        return false
                    }
                    apply(rewrite, active)
                    return false
                }
            }
            guard super.shouldChangeText(in: affectedCharRange, replacementString: replacementString) else {
                clearInput()
                return false
            }
            changingText = true
            DispatchQueue.main.async { [weak self] in self?.changingText = false }
            return true
        }
        guard super.shouldChangeText(in: affectedCharRange, replacementString: replacementString) else { return false }
        guard let owner else { return true }
        guard owner.presenter?.fieldSelections.shouldEdit(owner, range: affectedCharRange, replacement: replacementString ?? "", marked: hasMarkedText()) ?? true else { return false }
        changingText = true
        DispatchQueue.main.async { [weak self] in self?.changingText = false }
        return true
    }
    /// The Markdown editor's edit in place of the native one, as one undo
    /// step through native insertion.
    private func apply(_ rewrite: MarkupRewrite, _ markup: MarkdownEditing) {
        markup.applying = true
        applyingRewrite = true
        defer {
            applyingRewrite = false
            markup.applying = false
        }
        breakUndoCoalescing()
        undoManager?.beginUndoGrouping()
        // Each part its own native edit: typing coalescing would merge two
        // apart into one range that undo restores wrongly.
        for edit in rewrite.edits.reversed() {
            insertText(edit.text, replacementRange: edit.range)
            breakUndoCoalescing()
        }
        if let caret = rewrite.caret { setSelectedRange(NSRange(location: caret, length: 0)) }
        undoManager?.endUndoGrouping()
        breakUndoCoalescing()
        applyingRewrite = false
        markup.applying = false
        if !rewrite.edits.isEmpty { owner?.textDidChange(Notification(name: NSText.didChangeNotification, object: self)) }
        else if let owner { owner.presenter?.fieldSelections.inputDetails[owner.id] = nil }
    }
    /// AppKit posts no change while text is marked: the owner hears each one
    /// here, and a commit's steps as one (`settlingComposition`).
    package override func setMarkedText(_ string: Any, selectedRange: NSRange, replacementRange: NSRange) {
        let markedText = (string as? NSAttributedString)?.string ?? string as? String ?? ""
        if !hasMarkedText(), markedText.isEmpty, self.selectedRange().length == 0,
           replacementRange.location == NSNotFound || replacementRange.length == 0 {
            if let owner { owner.finishCompositionIfEnded(text: self.string) }
            return
        }
        if !hasMarkedText(), !markedText.isEmpty {
            guard owner?.presenter?.fieldSelections.beginComposition(owner) ?? true else { return }
        }
        // A composition that starts over a range holding hidden source first
        // deletes what that range shows, as the editor deletes it, and then
        // composes at the resulting caret. The deletion's `input` callback may
        // move the selection over more hidden source, so the live selection is
        // revalidated before `super.setMarkedText`.
        var replace = replacementRange
        if isEditable, markup != nil, !hasMarkedText(), let storage = textStorage {
            let marked = (string as? NSAttributedString)?.string ?? string as? String ?? ""
            // AppKit puts the marked text in after the deletion, and commits it
            // by taking it out and putting it back, each step under `maxlength`:
            // it must fit before anything goes.
            let allowsLimit = { (removed: Int) -> Bool in
                assert(removed <= storage.length)
                guard let owner = self.owner else { return true }
                return owner.presenter?.fieldSelections.replacing.contains(owner.id) == true
                    || TextInputLimit.allows(length: storage.length - removed, replacing: 0, with: marked.utf16.count, props: owner.props)
            }
            let clearInput = { if let owner = self.owner { owner.presenter?.fieldSelections.inputDetails[owner.id] = nil } }
            var revalidated = false
            var completed = false
            for _ in 0..<8 {
                let explicit = replace.location != NSNotFound
                let target = explicit ? replace : self.selectedRange()
                guard isEditable, !hasMarkedText(), self.textStorage === storage, owner == nil || owner?.textArea === self,
                      target.location != NSNotFound, NSMaxRange(target) <= storage.length else {
                    if revalidated { clearInput(); return }
                    completed = true
                    break
                }
                guard let active = self.markup else {
                    if revalidated, !allowsLimit(target.length) { clearInput(); return }
                    completed = true
                    break
                }
                guard !active.applying else {
                    if revalidated { clearInput(); return }
                    completed = true
                    break
                }
                if !revalidated, target.length == 0, !explicit {
                    completed = true
                    break
                }
                guard let rewrite = active.rewrite(target, with: marked, selection: self.selectedRange(), intent: .replace, in: storage) else {
                    if revalidated, !allowsLimit(target.length) { clearInput(); return }
                    completed = true
                    break
                }
                let before = storage.string
                let removed = rewrite.edits.reduce(0) { $0 + $1.range.length }
                if !allowsLimit(removed) { clearInput(); return }
                if rewrite.edits.contains(where: { $0.range.length > 0 }) {
                    // The app hears the deletion as its own input first.
                    let heard: Bool
                    if let owner, let fields = owner.presenter?.fieldSelections {
                        heard = fields.withIntent(owner, "deleteByComposition") {
                            fields.shouldEdit(owner, range: target, replacement: "", marked: false,
                                              stands: { [weak self, weak owner] in owner?.textArea === self })
                        }
                    } else {
                        heard = true
                    }
                    if !heard { return }
                    // `beforeinput` may have changed `maxlength`, editability, markup mode, selection, or source
                    // UTF-16 units: the edit is worked out again from the live field.
                    let liveTarget = explicit ? replace : self.selectedRange()
                    guard isEditable, !hasMarkedText(), self.textStorage === storage, owner == nil || owner?.textArea === self,
                          storage.string.utf16.elementsEqual(before.utf16),
                          liveTarget.location != NSNotFound, NSMaxRange(liveTarget) <= storage.length else {
                        clearInput()
                        return
                    }
                    var liveRewrite: MarkupRewrite?
                    if let active = self.markup {
                        guard !active.applying else {
                            clearInput()
                            return
                        }
                        liveRewrite = active.rewrite(liveTarget, with: marked, selection: self.selectedRange(), intent: .replace, in: storage)
                    }
                    if let liveRewrite, let active = self.markup {
                        let liveRemoved = liveRewrite.edits.reduce(0) { $0 + $1.range.length }
                        guard allowsLimit(liveRemoved) else {
                            clearInput()
                            return
                        }
                        if liveRewrite.edits.contains(where: { $0.range.length > 0 }) {
                            let deletion = MarkupRewrite(edits: liveRewrite.edits.map { ($0.range, "") },
                                                         caret: liveRewrite.edits.first?.range.location)
                            apply(deletion, active)
                            replace = NSRange(location: NSNotFound, length: 0)
                            revalidated = true
                            continue
                        } else if let place = liveRewrite.edits.first?.range.location {
                            clearInput()
                            placingCaret = true
                            setSelectedRange(NSRange(location: place, length: 0))
                            placingCaret = false
                            replace = NSRange(location: NSNotFound, length: 0)
                            revalidated = true
                            continue
                        } else {
                            clearInput()
                            return
                        }
                    } else {
                        // Markdown turned off, or no hidden source left under the live
                        // range: the composition replaces it natively.
                        clearInput()
                        guard allowsLimit(liveTarget.length) else { return }
                        completed = true
                        break
                    }
                } else if let place = rewrite.edits.first?.range.location {
                    // `target` held only kept hidden source (or an interior point):
                    // move the caret to the rewritten insertion point and compose there.
                    placingCaret = true
                    setSelectedRange(NSRange(location: place, length: 0))
                    placingCaret = false
                    replace = NSRange(location: NSNotFound, length: 0)
                    revalidated = true
                    continue
                } else {
                    // Empty marked text over only kept hidden source changes nothing.
                    clearInput()
                    return
                }
            }
            if !completed {
                clearInput()
                return
            }
        }
        markingText = true
        defer { markingText = false }
        if let selections = owner?.presenter?.fieldSelections {
            selections.withComposition(owner) { super.setMarkedText(string, selectedRange: selectedRange, replacementRange: replace) }
        } else { super.setMarkedText(string, selectedRange: selectedRange, replacementRange: replace) }
        owner?.markedTextChanged(self)
    }
    package override func unmarkText() {
        guard let owner else { super.unmarkText(); return }
        owner.settlingComposition(self) { super.unmarkText() }
        // A commit that changes no text posts no change: paint held back
        // while it was marked catches up here, along with a `direction` or decoration that came meanwhile.
        owner.restyleMarkup()
        owner.restyleDecorations()
        owner.applyBaseDirection(to: self)
        owner.applyTextAreaDecoration()
    }
    package override func insertText(_ string: Any, replacementRange: NSRange) {
        // AppKit clears `markedRange` before asking `shouldChangeText` for the
        // committing candidate; keep the composing flag active through `super`
        // so `beforeinput`/`input` stay `insertCompositionText` and precede `compositionend`.
        if hasMarkedText(), let selections = owner?.presenter?.fieldSelections {
            selections.withComposition(owner) { super.insertText(string, replacementRange: replacementRange) }
        } else {
            super.insertText(string, replacementRange: replacementRange)
        }
        if !hasMarkedText(), let owner { owner.finishCompositionIfEnded(text: self.string) }
    }

    /// Tab and Shift-Tab move the focus, the Markdown editor's too, as the
    /// web's textarea does; an app that wants a tab or an indent prevents
    /// the `key` and calls `setRangeText` (LLP 1045 D6).
    package override func insertTab(_ sender: Any?) {
        owner?.presenter?.flushKeyViewLoop()
        window?.selectNextKeyView(self)
    }
    package override func insertBacktab(_ sender: Any?) {
        owner?.presenter?.flushKeyViewLoop()
        window?.selectPreviousKeyView(self)
    }

    /// Return: the app's `beforeinput` first, then the Markdown editor's
    /// list continuation, else a line break (LLP 1045 D6).
    package override func insertNewline(_ sender: Any?) {
        guard isEditable, markup != nil, !hasMarkedText(), let owner, owner.isMarkdown else { super.insertNewline(sender); return }
        let line = {
            if !owner.formatMarkup("newline"), self.markup == nil, owner.textArea === self, self.isEditable {
                super.insertNewline(sender)
            }
        }
        if let fields = owner.presenter?.fieldSelections {
            fields.nativeEdit(owner, replacement: "\n", marked: false, stands: { [weak self, weak owner] in owner?.textArea === self }, line)
        } else { line() }
    }

    package override func performKeyEquivalent(with event: NSEvent) -> Bool {
        guard window?.firstResponder === self else { return super.performKeyEquivalent(with: event) }
        // An embedded/agent window need not own NSApp.keyWindow, so the
        // menu's responder lookup may miss its editor. Route the ordinary
        // undo chord straight to this text view's native manager.
        let modifiers = event.modifierFlags.intersection([.command, .shift, .control, .option])
        if isEditable, !hasMarkedText(), NodeView.commandKey(event) == "z" {
            if modifiers == .command { undo(nil); return true }
            if modifiers == [.command, .shift] { redo(nil); return true }
        }
        if markup != nil, event.modifierFlags.intersection([.command, .shift, .control, .option]) == [.command, .shift],
           NodeView.commandKey(event) == "c" {
            copyPlainText(nil); return true
        }
        if markup != nil, owner?.isMarkdown == true, isEditable, !hasMarkedText(),
           event.modifierFlags.intersection([.command, .shift, .control, .option]) == .command {
            switch NodeView.commandKey(event) {
            case "b": return owner?.formatMarkup("bold") == true
            case "i": return owner?.formatMarkup("italic") == true
            case "k": owner?.editMarkupLink(); return true
            default: break
            }
        }
        return super.performKeyEquivalent(with: event)
    }

    // NSTextView does not implement these responder actions. The Edit menu's
    // nil target must reach this editor's history, rather than NSWindow's.
    @objc package func undo(_ sender: Any?) {
        if isEditable, !hasMarkedText(), undoManager?.canUndo == true {
            if let fields = owner?.presenter?.fieldSelections { fields.history(owner, redo: false) { undoManager?.undo() } }
            else { undoManager?.undo() }
        }
    }
    @objc package func redo(_ sender: Any?) {
        if isEditable, !hasMarkedText(), undoManager?.canRedo == true {
            if let fields = owner?.presenter?.fieldSelections { fields.history(owner, redo: true) { undoManager?.redo() } }
            else { undoManager?.redo() }
        }
    }
    package override func validateMenuItem(_ item: NSMenuItem) -> Bool {
        if item.action == #selector(undo(_:)) { return isEditable && !hasMarkedText() && undoManager?.canUndo == true }
        if item.action == #selector(redo(_:)) { return isEditable && !hasMarkedText() && undoManager?.canRedo == true }
        if owner?.pastesFiles(item) == true { return isEditable }
        return super.validateMenuItem(item)
    }

    @objc package func copyPlainText(_ sender: Any?) {
        guard markup != nil, selectedRange().length > 0,
              let plain = MarkdownLink.installed?.plain(string, range: selectedRange(), atoms: owner?.props["atoms"] ?? "", faces: owner?.props["atomFaces"] ?? "", plain: owner?.isMarkdown != true, spoken: false) else { return }
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(plain, forType: .string)
    }
    // DOM's clipboard events, before the editor's own (Clipboard.swift).
    package override func copy(_ sender: Any?) {
        NodeView.fieldEdit(owner, #selector(NodeView.copy(_:))) {
            guard let markup, let storage = textStorage else { super.copy(sender); return }
            let selection = markup.copyRange(selectedRange(), in: storage)
            guard selection.length > 0 else { return }
            NSPasteboard.general.clearContents()
            NSPasteboard.general.setString((string as NSString).substring(with: selection), forType: .string)
        }
    }

    package override func cut(_ sender: Any?) { NodeView.fieldEdit(owner, #selector(NodeView.cut(_:))) { super.cut(sender) } }
    package override func paste(_ sender: Any?) { NodeView.fieldPaste(owner, self) { super.paste(sender) } }
    package override func pasteAsPlainText(_ sender: Any?) { NodeView.fieldPaste(owner, self) { super.pasteAsPlainText(sender) } }

    var placeholder = "" { didSet { needsDisplay = true } }
    /// The authored `::placeholder` colour (LLP 1104 D3); nil, the platform's.
    package var placeholderColor: NSColor? { didSet { if placeholderColor != oldValue { needsDisplay = true } } }
    package override func draw(_ dirtyRect: NSRect) {
        super.draw(dirtyRect)
        decorations?.drawLines(in: self)
        if !string.isEmpty, let owner, let lines = owner.fieldDrawnLines(currentColor: owner.fieldInk, force: markup != nil) {
            drawFieldLines(lines)
        }
        if string.isEmpty, !placeholder.isEmpty {
            let origin = textContainerOrigin
            let rect = NSRect(x: origin.x, y: origin.y, width: textContainer?.containerSize.width ?? bounds.width, height: bounds.height - origin.y)
            let placeholderInk = placeholderColor ?? (owner?.isNativeTextControl == true ? ThemeRoles.color("placeholder", in: self, or: NSColor.placeholderTextColor) : (textColor ?? SystemColor.canvasText).withAlphaComponent(0.3))
            var attributes: [NSAttributedString.Key: Any] = [
                .font: font ?? NSFont.systemFont(ofSize: NSFont.systemFontSize),
                .foregroundColor: placeholderInk,
            ]
            if let owner {
                attributes.merge(owner.fieldDecorationAttributes(currentColor: placeholderInk)) { _, next in next }
            }
            // Its lines are typed text's lines, by the line height typing takes.
            let style = (typingAttributes[.paragraphStyle] as? NSParagraphStyle)?.mutableCopy() as? NSMutableParagraphStyle ?? NSMutableParagraphStyle()
            // A Markdown editor's placeholder sits at its first line's start
            // (LLP 1045 D11), as UIKit's and the web's do: string drawing aligns
            // natural text by the app's layout direction, not the paragraph's,
            // so the side is said.
            if let markup {
                let direction = markup.direction(at: 0)
                style.baseWritingDirection = direction
                style.alignment = direction == .rightToLeft ? .right : .left
            } else if let owner {
                // A plain field's at its start, by its own direction (LLP 1001 §1).
                style.baseWritingDirection = owner.fieldBaseDirection
                style.alignment = owner.fieldAlignment
            }
            attributes[.paragraphStyle] = style
            drawingAntialiased(owner?.drawsAntialiased == true) { (placeholder as NSString).draw(in: rect, withAttributes: attributes) }
            if let lines = owner?.fieldDrawnLines(currentColor: placeholderInk), let context = NSGraphicsContext.current?.cgContext,
               let font = attributes[.font] as? NSFont {
                let shown = NSAttributedString(string: placeholder, attributes: attributes)
                lines.stroke(FieldLines.segments(of: shown, in: rect, wraps: true), font: font, in: context)
            }
        }
    }
}

extension NodeView {
    /// The node's `direction` as the base of every paragraph of a plain
    /// field's text, what is typed next and an empty field's, and its side
    /// where it has one (native, or said), keeping each paragraph's other
    /// attributes (LLP 1001 §1). Again after what can bring back another's:
    /// an undo, a composition's end, `markup` going. A Markdown editor says
    /// its own lines' (LLP 1045 D11). Attributes only: no edit, no event,
    /// no undo step.
    func applyBaseDirection(to tv: NSTextView) {
        guard (tv as? TextArea)?.markup == nil, !tv.hasMarkedText(), let storage = tv.textStorage else { return }
        let direction = fieldBaseDirection
        // An input's editor has its field's side always; a text area's where it is native or said.
        let alignment: NSTextAlignment? = tv !== textArea || isNativeTextControl || style["text_align"] != nil ? fieldAlignment : nil
        let directed = { (style: NSParagraphStyle?) -> NSParagraphStyle? in
            guard style?.baseWritingDirection != direction || (alignment != nil && style?.alignment != alignment) else { return nil }
            let next = style?.mutableCopy() as? NSMutableParagraphStyle ?? NSMutableParagraphStyle()
            next.baseWritingDirection = direction
            if let alignment { next.alignment = alignment }
            return next
        }
        storage.beginEditing()
        storage.enumerateAttribute(.paragraphStyle, in: NSRange(location: 0, length: storage.length)) { value, range, _ in
            if let next = directed(value as? NSParagraphStyle) { storage.addAttribute(.paragraphStyle, value: next, range: range) }
        }
        storage.endEditing()
        if let next = directed(tv.typingAttributes[.paragraphStyle] as? NSParagraphStyle) { tv.typingAttributes[.paragraphStyle] = next }
        if let next = directed(tv.defaultParagraphStyle) { tv.defaultParagraphStyle = next }
    }
}

extension NodeView {
    /// The caret: the author's `caret-color`, else AppKit's own (LLP 1115.000
    /// D7.9). CSS's `auto` is the text's colour, and a bare field's caret was
    /// that; a Mac's is the accent. Measured on macOS 27.0, light and dark:
    /// a plain `NSTextView`'s and an `NSTextField`'s editor's
    /// `insertionPointColor`, and `NSTextInsertionIndicator`'s colour, are
    /// `textInsertionPointColor`, which is the accent the person chose.
    var caretColor: NSColor {
        color("caret_color", color("accent_color", .textInsertionPointColor))
    }

    /// `autocorrect` as the author wrote it; nil when they said nothing (the
    /// prop is then absent: it is a prop, not a style row, so there is no
    /// written bit to read). An email, URL or password input says by its
    /// type that its text is not prose.
    var inputCorrection: Bool? {
        if textArea == nil, ["email", "url", "password"].contains((props["type"] ?? "").lowercased()) { return false }
        return props["autocorrect"].map { $0.lowercased() != "off" }
    }

    /// `spellcheck` as the author wrote it; nil when they said nothing.
    var inputSpellChecking: Bool? { props["spellcheck"].map { $0.lowercased() != "false" } }

    /// `writingsuggestions` as the author wrote it; nil when they said nothing.
    var inputWritingSuggestions: Bool? { props["writingSuggestions"].map { $0.lowercased() != "false" } }

    /// What `autocorrect`, `spellcheck` and `writingsuggestions` ask of an
    /// editor: a textarea's text view or an input's field editor. Only what the
    /// author wrote is written (LLP 1115.000 D7.7). Unsaid, each stays the
    /// person's: what AppKit gave the editor from System Settings and what they
    /// chose since in Edit ▸ Spelling and Grammar.
    func applyTextChecking(_ v: NSTextView) {
        v.writes(\.isAutomaticSpellingCorrectionEnabled, inputCorrection, held: &heldCorrection)
        v.writes(\.isContinuousSpellCheckingEnabled, inputSpellChecking, held: &heldSpelling)
        if #available(macOS 14.0, *) {
            v.writes(\.inlinePredictionType, inputWritingSuggestions.map { $0 ? .default : .no }, held: &heldInlinePrediction)
        }
        if #available(macOS 15.0, *) {
            v.writes(\.writingToolsBehavior, inputWritingSuggestions.map { $0 ? .default : .none }, held: &heldWritingTools)
        }
        v.keepsTypedText(inputCorrection == false)
    }

    func makeTextArea() {
        let f = TextArea(usingTextLayoutManager: true)
        f.replaceTextContainer(TextAreaContainer(size: f.textContainer?.size ?? .zero))
        f.owner = self
        f.allowsUndo = true
        f.isRichText = false
        f.importsGraphics = false
        f.drawsBackground = false
        f.textContainerInset = .zero
        f.textContainer?.lineFragmentPadding = 0
        f.isVerticallyResizable = true
        f.isHorizontallyResizable = false
        f.autoresizingMask = [.width]
        f.textContainer?.widthTracksTextView = true
        f.delegate = self
        let scroller = TextAreaScroll(frame: .zero)
        scroller.owner = self
        scroller.drawsBackground = false
        scroller.hasVerticalScroller = true
        scroller.autohidesScrollers = true
        scroller.documentView = f
        (clipBox ?? self).addSubview(scroller)
        textArea = f
        textAreaScroll = scroller
    }
    /// The app's value into the editor: the changed middle only, with the
    /// selection carried through (LLP 1045 D5). The value the editor already
    /// shows changes nothing, so a composition and its selection stand. A
    /// different one is held while text is marked, the last one written,
    /// and applied when the composition ends (`applyHeldValue`,
    /// `FieldComposition.swift`). The write is not typing, so the app does
    /// not hear it as `input`, and a person using VoiceOver hears none of it
    /// in a focused textarea, as in a browser's (LLP 1045 D5): AppKit posts
    /// a selection change for it, and VoiceOver, inferring an edit from
    /// that or from any value change posted, reads the text that went or
    /// spells what came as typing. AppKit posts nothing for a view that is
    /// no accessibility element, so the text view is none while the write
    /// lands.
    func writeValue(_ value: String, into f: NSTextView, heldFilter: Bool? = nil) {
        let filtered = heldFilter ?? (presenter?.fieldSelections.inputSource == id && fieldIsTextEntry)
        if f.string.utf16.elementsEqual(value.utf16) { pendingValue = nil; return }
        if f.hasMarkedText() || presenter?.fieldSelections.holdsCompositionValue(self) == true { pendingFiltered = filtered; pendingValue = value; return }
        let direction = filtered ? presenter?.fieldSelections.current(self).direction : nil
        pendingValue = nil
        writingValue = true
        defer { writingValue = false; toldText = nil }
        guard let edit = minimalTextEdit(from: f.string, to: value) else { return }
        // Native undo ranges refer to the old buffer. An external edit has
        // no position map for those ranges; discard only this view's history.
        f.breakUndoCoalescing()
        f.undoManager?.removeAllActions()
        let selection = f.selectedRange()
        let quiet = f is TextArea && f.window?.firstResponder === f && f.isAccessibilityElement()
        if quiet { f.setAccessibilityElement(false) }
        let applyEdit = {
            if let storage = f.textStorage, storage.length > 0, edit.range.length < storage.length {
                storage.replaceCharacters(in: edit.range, with: NSAttributedString(string: edit.text, attributes: f.typingAttributes))
            } else {
                f.string = value
            }
        }
        if let editor = (f as? TextArea)?.markup {
            editor.carryingFrozenReveal(through: edit, filtered: filtered, applyEdit)
        } else {
            applyEdit()
        }
        f.setSelectedRange(carrySelection(selection, through: edit, filtered: filtered))
        presenter?.fieldSelections.carried(self, direction: direction)
        if quiet { f.setAccessibilityElement(true) }
        (f as? TextArea)?.clearClicked()
        (f as? TextArea)?.markup?.bookmark = f.selectedRange()
        restyleMarkup()
        if f === textArea { applyTextAreaDecoration() }
    }
    func configureMarkup() {
        guard let f = textArea as? TextArea else { return }
        if usesAtomMarkup {
            if f.markup == nil {
                f.markup = MarkdownLink.installed?.editor()
                applyTextAreaDecoration()
                claimEditorReveal()
            }
        } else if let editor = f.markup, !f.hasMarkedText() {
            guard let storage = f.textStorage else { return }
            f.clearDeferredBlur()
            editor.detach(storage)
            f.typingAttributes = editor.plainAttributes
            f.markup = nil
            clearEditorReveal()
            applyBaseDirection(to: f) // the field's own, which the editor's plain look does not say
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
        f.isEditable = !disabled && props["editable"] != "false"
        f.isSelectable = !disabled
        applyTextChecking(f)
        f.contentType = Autofill.contentType(props["autocomplete"], fallback: nil)
        f.setAccessibilityLabel(props["accessibilityLabel"])
        f.setAccessibilityIdentifier(props["testId"])
        (f as? TextArea)?.placeholder = props["placeholder"] ?? ""
    }
    func styleTextArea() {
        guard let f = textArea, let t = text else { return }
        guard !f.hasMarkedText() else { layoutTextArea(); return }
        f.font = t.font(size: number("font_size", PageFacts.defaultRootFontSize), weight: Int(number("font_weight", 400)), family: Int(number("font_family")), italic: (style["font_style"]?.string) == "italic", numeric: Int(number("font_variant_numeric")),
            ligatures: Int(number("font_variant_ligatures")), stretch: CGFloat(number("font_stretch", 100)), variations: FontAxis.of(style),
            features: FontFeature.of(style))
        f.textColor = fieldInk
        f.insertionPointColor = caretColor
        (f as? TextArea)?.placeholderColor = placeholderColor
        f.drawAntialiased(drawsAntialiased)
        let native = isNativeTextControl && !fieldInCell
        textAreaScroll?.borderType = native ? .bezelBorder : .noBorder
        textAreaScroll?.focusRingType = native && !outlineNone && !authoredFocusOutline ? .default : .none
        textAreaScroll?.drawsBackground = native
        textAreaScroll?.backgroundColor = ThemeRoles.color("Field", in: self, or: .controlBackgroundColor)
        f.drawsBackground = native
        f.backgroundColor = ThemeRoles.color("Field", in: self, or: .textBackgroundColor)
        f.focusRingType = outlineNone || authoredFocusOutline ? .none : native ? .default : .exterior
        restyleFieldFocus()
        f.textContainerInset = native ? FieldChromeCache.textareaInset(for: effectiveAppearance, scale: pixelScale ?? 1) : .zero
        let paragraph = NSMutableParagraphStyle()
        if let font = f.font { paragraph.setLineHeight(usedLineHeight, font: font, scale: pixelScale ?? 1) }
        if (f as? TextArea)?.markup == nil { paragraph.baseWritingDirection = fieldBaseDirection }
        // A native one's unsaid alignment is `start`; one of `appearance: none` aligns each paragraph to the
        // base's start (natural) unless the author says otherwise.
        if isNativeTextControl || style["text_align"] != nil { paragraph.alignment = fieldAlignment }
        f.defaultParagraphStyle = paragraph
        var attributes: [NSAttributedString.Key: Any] = [.paragraphStyle: paragraph]
        if isNativeTextControl { attributes[.kern] = number("letter_spacing") }
        f.textStorage?.addAttributes(attributes, range: NSRange(location: 0, length: (f.string as NSString).length))
        f.typingAttributes.merge(attributes) { _, authored in authored }
        applyTextAreaDecoration()
        restyleMarkup()
        f.needsDisplay = true
        layoutTextArea()
    }
    /// Apply or clear composed `text-decoration-*` on a `textarea`: plain fields update
    /// storage and typing attributes (preserving selection and skipping marked IME text),
    /// while Markdown editors keep their storage attributes intact and redraw in `draw(_:)`.
    func applyTextAreaDecoration() {
        guard let f = textArea, !f.hasMarkedText() else { return }
        if (f as? TextArea)?.markup != nil {
            f.needsDisplay = true
            return
        }
        if drawsFieldLines { f.needsDisplay = true }
        let wanted = fieldDecorationAttributes(currentColor: fieldInk)
        let full = NSRange(location: 0, length: (f.string as NSString).length)
        let typingMatches = Self.sameFieldDecoration(f.typingAttributes, wanted)
        let storageMatches = f.textStorage.map { Self.attributedMatchesFieldDecoration($0, wanted) } ?? true
        guard !typingMatches || !storageMatches else { return }
        let selected = f.selectedRange()
        if let storage = f.textStorage, full.length > 0 {
            storage.beginEditing()
            for key in Self.fieldDecorationKeys { storage.removeAttribute(key, range: full) }
            if !wanted.isEmpty { storage.addAttributes(wanted, range: full) }
            storage.endEditing()
        }
        for key in Self.fieldDecorationKeys { f.typingAttributes.removeValue(forKey: key) }
        if !wanted.isEmpty { f.typingAttributes.merge(wanted) { _, next in next } }
        if f.selectedRange() != selected, NSMaxRange(selected) <= full.length {
            f.setSelectedRange(selected)
        }
        f.needsDisplay = true
    }
    func layoutTextArea() {
        guard let f = textArea, let scroller = textAreaScroll else { return }
        scroller.frame = isNativeTextControl ? bounds : contentBox()
        if let f = f as? TextArea {
            if isNativeTextControl, let rect = kernelContentBox {
                let clip = scroller.contentView.frame
                f.nativeOrigin = NSPoint(x: max(0, rect.minX - clip.minX), y: max(0, rect.minY - clip.minY))
                f.textContainer?.widthTracksTextView = false
                f.textContainer?.containerSize.width = rect.width
            } else {
                f.nativeOrigin = nil
                f.textContainer?.widthTracksTextView = true
            }
        }
        f.minSize = NSSize(width: 0, height: scroller.contentSize.height)
        f.maxSize = NSSize(width: CGFloat.greatestFiniteMagnitude, height: CGFloat.greatestFiniteMagnitude)
        f.setFrameSize(NSSize(width: scroller.contentSize.width, height: max(f.frame.height, scroller.contentSize.height)))
        layoutResizeGrip()
    }
    package func textView(_ textView: NSTextView, shouldChangeTextIn affectedCharRange: NSRange, replacementString: String?) -> Bool {
        presenter?.fieldSelections.replacing.contains(id) == true
            || (textView as? TextArea)?.applyingRewrite == true
            || TextInputLimit.allows(textView.string, range: affectedCharRange, replacement: replacementString ?? "", props: props)
    }
    package func textDidChange(_ notification: Notification) {
        guard let f = textArea else { return }
        if let editor = (f as? TextArea)?.markup, editor.applying || editor.styling { return }
        (f as? TextArea)?.clearClicked()
        f.needsDisplay = true
        if let area = f as? TextArea, let editor = area.markup {
            if editor.pressing { area.editedDuringPress = true }
            else { setEditorReveal(area.focused ? area.selectedRange() : nil) }
        }
        // What AppKit says of the app's own value going in, or of a
        // composition's commit in its steps, is not typing.
        if !disabled, !writingValue { typedText(f.string) }
        if !writingValue, !f.hasMarkedText() { presenter?.fieldSelections.finishComposition(self, value: f.string) }
        if !writingValue { applyHeldValue(to: f) }
        configureMarkup()
        restyleMarkup()
        applyBaseDirection(to: f) // an undo brings back the attributes of the text it restores
        applyTextAreaDecoration()
        publishMarkupSelection()
    }
    package func textDidBeginEditing(_ notification: Notification) {
        presenter?.collections.pinsChanged()
        publishMarkupSelection(force: true)
    }
    package func textView(_ textView: NSTextView, willChangeSelectionFromCharacterRange old: NSRange, toCharacterRange new: NSRange) -> NSRange {
        guard let f = textView as? TextArea else { return new }
        if let range = f.backwardRange { return range }
        // A person's selection beside a hidden link destination (LLP 1045 D5).
        guard let editor = f.markup, let storage = f.textStorage else { return new }
        let edited = f.markupLength != storage.length
        f.markupLength = storage.length
        guard !edited, !editor.applying, !editor.styling, !f.changingText, !f.placingCaret, !f.hasMarkedText(),
              NSMaxRange(new) <= storage.length else { return new }
        let keyDriven = f.handlingKey
        let pointerPress = editor.pressing && !f.settingScriptSelection && !keyDriven
        if editor.pressing {
            if keyDriven {
                f.keyMovedDuringPress = true
                f.scriptedDuringPress = false
            } else if pointerPress {
                f.keyMovedDuringPress = false
                f.scriptedDuringPress = false
            }
        }
        return editor.place(new, from: old, in: storage, press: pointerPress)
    }
    package func textViewDidChangeSelection(_ notification: Notification) {
        guard let f = textArea as? TextArea, let editor = f.markup, !editor.applying, !editor.styling, !f.hasMarkedText() else { return }
        if f.window?.firstResponder === f { editor.bookmark = f.selectedRange() }
        if !editor.pressing { restyleMarkup(selectionMoved: true) }
        publishMarkupSelection()
    }
    package func textDidEndEditing(_ notification: Notification) {
        presenter?.collections.pinsChanged()
        leavingFocus {
            showFieldFocus(false)
            textAreaScroll?.noteFocusRingMaskChanged()
            presenter?.fieldSelections.endCompositionBeforeBlur(self, value: textArea?.string ?? "")
            presenter?.commitEdit(id, textArea?.string ?? "", change: handlers.contains("change"))
            presenter?.blur(id)
        }
    }
}

private var heldSubstitutions: UInt8 = 0
private var heldCorrection: UInt8 = 0
private var heldSpelling: UInt8 = 0
private var heldInlinePrediction: UInt8 = 0
private var heldWritingTools: UInt8 = 0

extension NSTextView {
    /// A switch the author may have written. While they say what it is, it
    /// is that, and what the view had (AppKit's, or the person's) is held;
    /// when they say nothing it is given back and then left alone. The
    /// window's one field editor serves every field, so a field that says
    /// nothing must not keep the last field's answer.
    func writes<T: Equatable>(_ path: ReferenceWritableKeyPath<NSTextView, T>, _ value: T?, held key: UnsafeRawPointer) {
        let held = objc_getAssociatedObject(self, key) as? T
        if let value {
            if held == nil { objc_setAssociatedObject(self, key, self[keyPath: path], .OBJC_ASSOCIATION_RETAIN_NONATOMIC) }
            if self[keyPath: path] != value { self[keyPath: path] = value }
        } else if let held {
            objc_setAssociatedObject(self, key, nil, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
            if self[keyPath: path] != held { self[keyPath: path] = held }
        }
    }

    /// No correction keeps the text as typed, as HTML's `autocorrect="off"`
    /// asks: no smart quotes or dashes and no text replacement, which
    /// AppKit would otherwise apply after a pause in typing. What the view
    /// had (AppKit's, or the person's from the Substitutions menu) is held,
    /// and given back once correction is allowed again: for the window's one
    /// field editor, when a field that allows it takes the focus.
    func keepsTypedText(_ keep: Bool) {
        let held = objc_getAssociatedObject(self, &heldSubstitutions) as? [Bool]
        if keep, held == nil {
            objc_setAssociatedObject(self, &heldSubstitutions, [isAutomaticQuoteSubstitutionEnabled, isAutomaticDashSubstitutionEnabled, isAutomaticTextReplacementEnabled], .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
            isAutomaticQuoteSubstitutionEnabled = false
            isAutomaticDashSubstitutionEnabled = false
            isAutomaticTextReplacementEnabled = false
        } else if !keep, let held {
            objc_setAssociatedObject(self, &heldSubstitutions, nil, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
            isAutomaticQuoteSubstitutionEnabled = held[0]
            isAutomaticDashSubstitutionEnabled = held[1]
            isAutomaticTextReplacementEnabled = held[2]
        }
    }
}

/// An input's field: `focus` when it takes the focus (its field editor then
/// edits it), as the web fires it, not at its first edit
/// (`controlTextDidBeginEditing`; jukebox F23). `blur` is
/// `controlTextDidEndEditing`, which AppKit sends whenever the editor leaves.
/// Its cell serves the node's ARIA attributes (`FieldCell`, Accessibility.swift).
final class Field: NSTextField {
    private var mappingMouse = false
    override func convert(_ point: NSPoint, from view: NSView?) -> NSPoint {
        spaceConverted(point, from: view, owner: fieldOwner, mapping: mappingMouse) { super.convert($0, from: $1) }
    }
    override func mouseDown(with event: NSEvent) {
        pressingField(delegate, event, self) {
            let prev = mappingMouse; mappingMouse = true; defer { mappingMouse = prev }
            super.mouseDown(with: event)
        }
    }
    /// A `type="number"` input's node: the field is AppKit's stepper (incrementor) to accessibility.
    var numberOwner: NodeView? {
        guard let node = fieldOwner, node.props["type"]?.lowercased() == "number" else { return nil }
        return node
    }
    /// AppKit serves the field's protocol role and its cell's legacy attributes.
    override func accessibilityRole() -> NSAccessibility.Role? {
        if comboOwner != nil { return .comboBox }
        return numberOwner != nil ? .incrementor : cell?.accessibilityRole() ?? super.accessibilityRole()
    }
    // A combobox's expanded state and a number input's bounds and steps are
    // served by the cell (`FieldCell`), for those inputs alone. Do not
    // implement their typed methods here: AppKit's accessibility server
    // offers an attribute or an action for every instance of a class that
    // implements its typed method.
    /// A number input's bounds, which its cell serves.
    var numberBounds: (min: NSNumber?, max: NSNumber?)? {
        guard let owner = numberOwner else { return nil }
        let stepping = NumberStepping(owner.props)
        return (stepping.min.map { NSDecimalNumber(decimal: $0) }, stepping.max.map { NSDecimalNumber(decimal: $0) })
    }
    override class var cellClass: AnyClass? { get { FieldCell.self } set {} }
    override func becomeFirstResponder() -> Bool { focused(delegate) { super.becomeFirstResponder() } }
    override var focusRingMaskBounds: NSRect { uncovered(bareFieldMask(self) ?? super.focusRingMaskBounds) }
    override func drawFocusRingMask() { if !drawBareFieldMask(self) { super.drawFocusRingMask() } }
}
/// The editor an `input`'s field edits in (`FieldCell.fieldEditor(for:)`):
/// one for the session's fields, as a window has one for its own, so what
/// a person turns on in one field (Edit ▸ Spelling and Grammar) is on in the
/// next, as in any AppKit window. It is not the window's own because it
/// tells the field's node what that one tells nobody: each change of the
/// text an input method is composing (`markedTextChanged`), and a `copy`,
/// `cut` or `paste` before it happens, for the node or an ancestor that
/// hears one.
final class FieldEditor: NSTextView {
    private var mappingMouse = false
    override func convert(_ point: NSPoint, from view: NSView?) -> NSPoint {
        spaceConverted(point, from: view, owner: owner, mapping: mappingMouse) { super.convert($0, from: $1) }
    }
    override func mouseDown(with event: NSEvent) {
        pressingField(owner, event, self) {
            let prev = mappingMouse; mappingMouse = true; defer { mappingMouse = prev }
            super.mouseDown(with: event)
        }
    }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { NodeView.countsFirstMouse(event) || super.acceptsFirstMouse(for: event) }
    override func insertTab(_ sender: Any?) {
        owner?.presenter?.flushKeyViewLoop()
        super.insertTab(sender)
    }
    override func insertBacktab(_ sender: Any?) {
        owner?.presenter?.flushKeyViewLoop()
        super.insertBacktab(sender)
    }
    override func doCommand(by selector: Selector) {
        owner?.presenter?.flushKeyViewLoop()
        let types = ["deleteBackward:": "deleteContentBackward", "deleteForward:": "deleteContentForward", "deleteWordBackward:": "deleteWordBackward", "deleteWordForward:": "deleteWordForward", "deleteToBeginningOfLine:": "deleteSoftLineBackward", "deleteToEndOfLine:": "deleteSoftLineForward", "deleteToBeginningOfParagraph:": "deleteHardLineBackward", "deleteToEndOfParagraph:": "deleteHardLineForward"]
        if let type = types[NSStringFromSelector(selector)], let fields = owner?.presenter?.fieldSelections {
            fields.withIntent(owner, type) { super.doCommand(by: selector) }
        } else { super.doCommand(by: selector) }
    }
    @objc func undo(_ sender: Any?) {
        guard isEditable, !hasMarkedText(), undoManager?.canUndo == true else { return }
        if let fields = owner?.presenter?.fieldSelections { fields.history(owner, redo: false) { undoManager?.undo() } }
        else { undoManager?.undo() }
    }
    @objc func redo(_ sender: Any?) {
        guard isEditable, !hasMarkedText(), undoManager?.canRedo == true else { return }
        if let fields = owner?.presenter?.fieldSelections { fields.history(owner, redo: true) { undoManager?.redo() } }
        else { undoManager?.redo() }
    }
    override func performKeyEquivalent(with event: NSEvent) -> Bool {
        let modifiers = event.modifierFlags.intersection([.command, .shift, .control, .option])
        if window?.firstResponder === self, NodeView.commandKey(event) == "z" {
            if modifiers == .command { undo(nil); return true }
            if modifiers == [.command, .shift] { redo(nil); return true }
        }
        return super.performKeyEquivalent(with: event)
    }

    static func make() -> FieldEditor {
        let editor = FieldEditor(frame: .zero)
        editor.isFieldEditor = true
        // An undo or redo restores the attributes of the text it brings back after
        // the change it posts: the field's `direction` again once it is done (LLP 1001 §1).
        for name in [NSNotification.Name.NSUndoManagerDidUndoChange, .NSUndoManagerDidRedoChange] {
            editor.undoObservers.append(NotificationCenter.default.addObserver(forName: name, object: nil, queue: nil) { [weak editor] note in
                guard Thread.isMainThread else { return } // a text view's undo is on the main thread; another's is not this editor's
                MainActor.assumeIsolated {
                    guard let editor, let manager = note.object as? UndoManager, manager === editor.undoManager, let owner = editor.owner else { return }
                    owner.applyBaseDirection(to: editor)
                    owner.applyFieldEditorDecoration(to: editor)
                }
            })
        }
        return editor
    }
    private var undoObservers: [NSObjectProtocol] = []
    deinit { undoObservers.forEach(NotificationCenter.default.removeObserver) }
    var owner: NodeView? { (delegate as? NSTextField)?.fieldOwner }
    // Keep `FieldEditor` without a `draw(_:)` override so AppKit retains TextKit 2
    // (`textLayoutManager != nil`); custom field decoration lines draw in `EditorLinesView`.
    override func readSelection(from pasteboard: NSPasteboard, type: NSPasteboard.PasteboardType) -> Bool {
        guard owner?.props["type"]?.lowercased() == "number" else {
            return super.readSelection(from: pasteboard, type: type)
        }
        let rich = pasteboard.readObjects(forClasses: [NSAttributedString.self], options: nil)?.first as? NSAttributedString
        guard let text = pasteboard.string(forType: .string) ?? rich?.string else { return false }
        insertText(text, replacementRange: NSRange(location: NSNotFound, length: 0))
        return true
    }
    override func insertText(_ string: Any, replacementRange: NSRange) {
        let wasMarked = hasMarkedText()
        defer { if !hasMarkedText(), let owner { owner.finishCompositionIfEnded(text: self.string) } }
        let commit: (Any) -> Void = { text in
            if wasMarked, let selections = self.owner?.presenter?.fieldSelections {
                selections.withComposition(self.owner) { super.insertText(text, replacementRange: replacementRange) }
            } else {
                super.insertText(text, replacementRange: replacementRange)
            }
        }
        guard owner?.props["type"]?.lowercased() == "number",
              let text = (string as? NSAttributedString)?.string ?? string as? String else {
            commit(string); return
        }
        let range = replacementRange.location == NSNotFound ? (wasMarked ? markedRange() : selectedRange()) : replacementRange
        let filtered = NumberStepping.insertion(text, in: self.string, range: range)
        if !text.isEmpty, filtered.isEmpty, !wasMarked { return }
        commit(filtered)
    }
    override func shouldChangeText(in affectedCharRange: NSRange, replacementString: String?) -> Bool {
        guard super.shouldChangeText(in: affectedCharRange, replacementString: replacementString) else { return false }
        guard let owner else { return true }
        return owner.presenter?.fieldSelections.shouldEdit(owner, range: affectedCharRange, replacement: replacementString ?? "", marked: hasMarkedText()) ?? true
    }
    override func setMarkedText(_ string: Any, selectedRange: NSRange, replacementRange: NSRange) {
        let markedText = (string as? NSAttributedString)?.string ?? string as? String ?? ""
        if !hasMarkedText(), markedText.isEmpty, self.selectedRange().length == 0,
           replacementRange.location == NSNotFound || replacementRange.length == 0 {
            if let owner { owner.finishCompositionIfEnded(text: self.string) }
            return
        }
        if !hasMarkedText(), !markedText.isEmpty {
            guard owner?.presenter?.fieldSelections.beginComposition(owner) ?? true else { return }
        }
        if let selections = owner?.presenter?.fieldSelections {
            selections.withComposition(owner) { super.setMarkedText(string, selectedRange: selectedRange, replacementRange: replacementRange) }
        } else { super.setMarkedText(string, selectedRange: selectedRange, replacementRange: replacementRange) }
        owner?.markedTextChanged(self)
    }
    override func unmarkText() {
        guard let owner else { super.unmarkText(); return }
        owner.settlingComposition(self) { super.unmarkText() }
        self.owner?.styleFieldEditor(self) // a `direction` that came while it composed, for whichever field has it now
    }
    override func copy(_ sender: Any?) { NodeView.fieldEdit(owner, #selector(NodeView.copy(_:))) { super.copy(sender) } }
    override func cut(_ sender: Any?) { NodeView.fieldEdit(owner, #selector(NodeView.cut(_:))) { super.cut(sender) } }
    override func paste(_ sender: Any?) { NodeView.fieldPaste(owner, self) { super.paste(sender) } }
    override func pasteAsPlainText(_ sender: Any?) { NodeView.fieldPaste(owner, self) { super.pasteAsPlainText(sender) } }
    override func validateMenuItem(_ item: NSMenuItem) -> Bool { owner?.pastesFiles(item) == true ? isEditable : super.validateMenuItem(item) }
}
final class SecureField: NSSecureTextField {
    override func mouseDown(with event: NSEvent) {
        // AppKit's secure editor is its own, not the session's `FieldEditor`:
        // a press while editing is taken here and handed to it. Under a layer
        // transform, track clicks and drags through the node's plane so
        // `NSSecureTextView` never reads untransformed mouseUp/drag coordinates.
        if let owner = fieldOwner, owner.usesSpacePointerMap(for: self) {
            return pressingField(delegate, event, currentEditor() ?? self) { trackTransformedPress(event, owner: owner) }
        }
        if let editor = currentEditor() { return pressingField(delegate, event, editor) { editor.mouseDown(with: event) } }
        pressingField(delegate, event, self) { super.mouseDown(with: event) }
    }
    override func hitTest(_ point: NSPoint) -> NSView? {
        let hit = super.hitTest(point)
        // A Control-click is a menu's: AppKit asks the hit view, the editor.
        guard let editor = currentEditor() as? NSView, hit === editor || hit?.isDescendant(of: editor) == true else { return hit }
        if let owner = fieldOwner, owner.usesSpacePointerMap(for: self),
           NSApp.currentEvent?.modifierFlags.contains(.control) != true { return self }
        guard let down = NSApp.currentEvent, down.type == .leftMouseDown, !down.modifierFlags.contains(.control) else { return hit }
        return self
    }
    // Editing, it has the focus already: the window's click must not begin it again.
    override var acceptsFirstResponder: Bool { currentEditor() == nil && super.acceptsFirstResponder }
    override class var cellClass: AnyClass? { get { SecureFieldCell.self } set {} }
    override func becomeFirstResponder() -> Bool { focused(delegate) { super.becomeFirstResponder() } }
    override var focusRingMaskBounds: NSRect { uncovered(bareFieldMask(self) ?? super.focusRingMaskBounds) }
    override func drawFocusRingMask() { if !drawBareFieldMask(self) { super.drawFocusRingMask() } }
}
extension NSTextField {
    var fieldOwner: NodeView? { delegate as? NodeView }
    var comboOwner: NodeView? {
        guard let node = fieldOwner, node.props["accessibilityRole"] == "combobox" else { return nil }
        return node
    }
    func comboboxAttribute(_ attribute: NSAccessibility.Attribute) -> Any? {
        guard comboOwner != nil else { return nil }
        switch attribute {
        case .role: return NSAccessibility.Role.comboBox.rawValue
        case .roleDescription: return NSAccessibility.Role.comboBox.description(with: nil)
        case .expanded: return comboOwner?.props["accessibilityExpanded"] == "true"
        default: return nil
        }
    }
}
/// A native search input's field (`SearchFieldCell`, NativeFieldsMac.swift).
final class SearchField: NSSearchField {
    private var mappingMouse = false
    override func convert(_ point: NSPoint, from view: NSView?) -> NSPoint {
        spaceConverted(point, from: view, owner: fieldOwner, mapping: mappingMouse) { super.convert($0, from: $1) }
    }
    override func mouseDown(with event: NSEvent) {
        pressingField(delegate, event, self) {
            let prev = mappingMouse; mappingMouse = true; defer { mappingMouse = prev }
            super.mouseDown(with: event)
        }
    }
    override func accessibilityRole() -> NSAccessibility.Role? {
        comboOwner != nil ? .comboBox : cell?.accessibilityRole() ?? super.accessibilityRole()
    }
    override class var cellClass: AnyClass? { get { SearchFieldCell.self } set {} }
    override func becomeFirstResponder() -> Bool { focused(delegate) { super.becomeFirstResponder() } }
    override var focusRingMaskBounds: NSRect { uncovered(bareFieldMask(self) ?? super.focusRingMaskBounds) }
    override func drawFocusRingMask() { if !drawBareFieldMask(self) { super.drawFocusRingMask() } }
}
#endif
