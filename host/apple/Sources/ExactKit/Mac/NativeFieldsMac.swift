// @ref LLP 1104 D3–D6: AppKit chrome around the kernel's editor content rect.
#if os(macOS)
import AppKit
import CoreText

extension NodeView {
    /// AppKit's bezel cannot be recoloured. A themed input paints its
    /// ground through Exact's box and keeps the kernel's editor geometry.
    var fieldGround: CGColor? {
        guard field != nil, pageField == nil, isNativeTextControl, !fieldInCell,
              let color = ThemeRoles.color("Field", in: self) else { return nil }
        var ground: CGColor?
        effectiveAppearance.performAsCurrentDrawingAppearance { ground = color.cgColor }
        return ground
    }
    func fieldOutline() -> CGPath? { nil }
    var isNativeTextControl: Bool {
        (field != nil || textArea != nil) && props["markup"] != "markdown" && style["appearance"]?.string != "none"
    }
    /// The rect a native field's cell sets its text in: the content box's
    /// line, out by the field editor's line fragment padding, which the
    /// kernel's chrome holds (`FieldChromeCache.measure`), so the glyphs
    /// start at the content box's edge. A grouped row's field is out by it
    /// already (`layoutField`).
    func nativeEditorRect(in proposed: NSRect) -> NSRect? {
        guard pageField == nil, isNativeTextControl, let rect = kernelContentBox else { return nil }
        // Layout's insets less what the drawn box lost to the pixel grid, so
        // the text keeps layout's width (`PixelGridMac.swift`).
        let content = proposed.insetBy(left: rect.minX, top: rect.minY,
            right: max(0, layoutBounds.width - rect.maxX) + bounds.width - layoutBounds.width,
            bottom: max(0, layoutBounds.height - rect.maxY) + bounds.height - layoutBounds.height)
        let line = field?.font.map { cssLine(in: content, font: $0) } ?? content
        return fieldInCell ? line : line.insetBy(dx: -Self.editorPadding, dy: 0)
    }
    /// An input the author draws (`appearance: none`) has the kernel's
    /// content box for its frame; its line is placed as a native one's, and
    /// AppKit's horizontal placement is kept.
    func authoredEditorRect(_ appKit: NSRect, in proposed: NSRect) -> NSRect? {
        guard pageField == nil, !isNativeTextControl, let font = field?.font else { return nil }
        let line = cssLine(in: proposed, font: font)
        return NSRect(x: appKit.minX, y: line.minY, width: appKit.width, height: line.height)
    }
    /// The rect a single-line cell passes to `select(withFrame:)` and
    /// `edit(withFrame:)`: AppKit puts a borderless field's editor at the rect
    /// it is given without calling `drawingRect(forBounds:)`, whereas a
    /// bezeled or bordered cell calls `drawingRect(forBounds:)` itself and
    /// would inset twice if given an already-inset rect.
    func editorRect(for proposed: NSRect, framed: Bool) -> NSRect {
        guard !framed else { return proposed }
        return nativeEditorRect(in: proposed) ?? authoredEditorRect(proposed, in: proposed) ?? proposed
    }
    /// Where NSTextFieldCell must draw and edit a single-line input's text so
    /// its glyphs stand where CSS puts them and stay stationary on focus
    /// (LLP 1008 §3). CSS centres the line box in the content box (Chrome's
    /// inner editor) and puts the baseline half the leading below the line
    /// box's top; the cell draws its line at the rect's top, the baseline the
    /// font's ascent, rounded to a point, below it (the field is flipped).
    /// Snapping `top` to backing pixels and flooring the height to the field
    /// editor's single-line height keeps AppKit's focus clip view aligned
    /// without expanding or scrolling on focus.
    func cssLine(in box: NSRect, font: NSFont) -> NSRect {
        guard box.height > 0 else { return NSRect(x: box.minX, y: box.minY, width: box.width, height: 0) }
        let scale = max(1, pixelScale ?? 1)
        let (above, below) = CSSLineBox.extents(font as CTFont, height: usedLineHeight, scale: scale)
        let baseline = box.minY + (box.height - above - below) / 2 + above
        let rawTop = max(box.minY, baseline - CSSLineBox.content(font as CTFont).0)
        let top = max(box.minY, (rawTop * scale).rounded() / scale)
        let cssHeight = ceil(max(0, min(box.maxY, baseline + below) - top) * scale) / scale
        let height = max(cssHeight, Self.fieldEditorLineHeight(for: font, scale: scale))
        return NSRect(x: box.minX, y: top, width: box.width, height: height)
    }
    private static let fieldLineProbe: (storage: NSTextStorage, layout: NSLayoutManager, container: NSTextContainer) = {
        let storage = NSTextStorage(), layout = NSLayoutManager()
        let container = NSTextContainer(size: NSSize(width: 10_000, height: 10_000))
        layout.addTextContainer(container)
        storage.addLayoutManager(layout)
        return (storage, layout, container)
    }()
    private static var fieldLineHeights: [NSFont: CGFloat] = [:]
    /// The minimum single-line height AppKit's field editor expands to for
    /// `font`, rounded up to backing device pixels at `scale`.
    private static func fieldEditorLineHeight(for font: NSFont, scale: CGFloat) -> CGFloat {
        let raw: CGFloat
        if let cached = fieldLineHeights[font] {
            raw = cached
        } else {
            let probe = fieldLineProbe
            probe.storage.setAttributedString(NSAttributedString(string: "Hg", attributes: [.font: font]))
            probe.layout.ensureLayout(for: probe.container)
            let fragment = probe.layout.numberOfGlyphs > 0
                ? probe.layout.lineFragmentRect(forGlyphAt: 0, effectiveRange: nil).height : 0
            let cell = (" " as NSString).size(withAttributes: [.font: font]).height
            raw = max(fragment, cell, probe.layout.defaultLineHeight(for: font))
            if fieldLineHeights.count >= 256 { fieldLineHeights.removeAll(keepingCapacity: true) }
            fieldLineHeights[font] = raw
        }
        return ceil(raw * scale) / scale
    }
    static let editorPadding = NSTextView.fieldEditor().textContainer?.lineFragmentPadding ?? 0
    func layoutField() {
        // A field the window's toolbar hosts is AppKit's to place and to style (LLP 1115.002 D2).
        guard let field, pageField == nil else { return }
        // AppKit sets a borderless field's text in from its frame by the field
        // editor's line fragment padding (2 points, which the cell's drawing
        // rect leaves out). Out by that on each side, a grouped row's field
        // has its text at the node's edges, where a row's title does, and an
        // author-drawn one at its content box's, where CSS puts it.
        let out = fieldInCell || !isNativeTextControl ? Self.editorPadding : 0
        field.frame = (isNativeTextControl ? bounds : contentBox()).insetBy(dx: -out, dy: 0)
        layoutStepper() // a number input's stepper takes the field's trailing end (LLP 1116.007 D4)
        field.needsDisplay = true
    }
    /// The AppKit class an input's field is: a password's secure field; a
    /// native search input's `NSSearchField` (LLP 1115 D8: its magnifier, its
    /// clear button, Escape clearing it); a plain field otherwise, including
    /// a search input the author draws (`appearance: none`).
    var wantedFieldClass: FieldClass {
        if props["type"] == "password" { return .secure }
        if props["type"] == "search", props["markup"] != "markdown", style["appearance"]?.string != "none" { return .search }
        return .plain
    }
    /// A different class on AppKit, so a changed `type` or appearance remakes
    /// the field in place, keeping its editing and selection.
    func remakeFieldIfNeeded() {
        guard let f = field else { return }
        // A field lent to an alert is remade there, in its accessory view
        // (`AlertHost.relend`); the toolbar's header takes back a field that
        // is no longer a search field's (HeaderMac.swift).
        if pageField != nil {
            if FieldClass(f) != wantedFieldClass.lentToAlert { presenter?.alerts.relend(self) }
            return
        }
        let wanted = wantedFieldClass
        guard FieldClass(f) != wanted else { return }
        let n = makeField(wanted)
        n.frame = f.frame
        n.stringValue = f.stringValue
        n.font = f.font
        n.textColor = f.textColor
        // A style can remake it (`appearance`), and a style's pass assigns
        // no props.
        applyPlaceholder(n)
        applyFieldProps(n)
        replaceField(f, with: n) {
            f.removeFromSuperview()
            (clipBox ?? self).addSubview(n)
        }
    }
    /// What the field's props say of it besides its value and placeholder.
    func applyFieldProps(_ f: NSTextField) {
        f.contentType = Autofill.contentType(props["autocomplete"], fallback: nil) // LLP 1102 §3.6
        f.isEnabled = !disabled
        f.isEditable = !disabled && props["editable"] != "false"
    }
    /// `n` in `f`'s place, which `install` puts it in, keeping the editing
    /// and its selection.
    func replaceField(_ f: NSTextField, with n: NSTextField, install: () -> Void) {
        if let editor = f.currentEditor() as? NSTextView {
            editor.showEditorLines(of: nil)
        }
        let selection = editingEditor.map { presenter?.fieldSelections.current(self) ?? FieldSelection($0.selectedRange()) }
        keepingEditing(f) {
            install()
            field = n
            if let selection, n.window?.makeFirstResponder(n) == true {
                if let selections = presenter?.fieldSelections { selections.restore(self, selection) }
                else { _ = showSelection(selection.range) }
            }
        }
    }
    func styleNativeField() {
        remakeFieldIfNeeded()
        guard let field, pageField == nil else { return }
        let native = isNativeTextControl
        // @ref LLP 1115.002 D6 — a grouped form's field has no bezel, no
        // ground and no ring: the row is the field, as SwiftUI's `Form` has it.
        let themed = fieldGround != nil
        let bezel = native && !fieldInCell && !themed
        let standard = FieldChromeCache.platformField(kind: FieldClass(field).chromeKind)
        field.isBezeled = bezel
        field.bezelStyle = standard.bezelStyle
        field.drawsBackground = bezel && standard.drawsBackground
        field.backgroundColor = bezel ? standard.backgroundColor : .clear
        field.applyExactControlSize(native ? style["control_size"]?.string : nil)
        let offsetRing = (style["outline_offset"]?.number ?? 0) != 0
        let ringType: NSFocusRingType = outlineNone || authoredFocusOutline || (native && fieldInCell) || (themed && !offsetRing) ? .none : native && !themed ? .default : .exterior
        if field.focusRingType != ringType {
            field.focusRingType = ringType
            field.noteFocusRingMaskChanged()
        }
        restyleFieldFocus()
        syncFieldSide()
        let decorated = !fieldDecorationAttributes(currentColor: fieldInk).isEmpty
        if editingEditor == nil, native || decorated || fieldHadDecoration {
            field.attributedStringValue = NSAttributedString(string: field.stringValue, attributes: fieldTextAttributes)
            fieldHadDecoration = decorated
        }
        if let editor = field.currentEditor() as? NSTextView { styleFieldEditor(editor) }
        applyPlaceholder(field)
        field.needsDisplay = true // its cell reads `-webkit-font-smoothing` as it draws
        layoutField()
    }
    /// The field's own alignment and base direction, set once no editor has
    /// it: the control's setters, its cell's too, end an editor's editing,
    /// which a new `direction` (an unsaid `start` changing side) must not.
    /// Its editor takes both meanwhile (`styleFieldEditor`), and the field
    /// at the end of the editing.
    func syncFieldSide() {
        guard let field, field.currentEditor() == nil else { return }
        if field.alignment != fieldAlignment { field.alignment = fieldAlignment }
        if field.baseWritingDirection != fieldBaseDirection { field.baseWritingDirection = fieldBaseDirection }
        let wanted = fieldDecorationAttributes(currentColor: fieldInk)
        let decorated = !wanted.isEmpty
        if pageField == nil, decorated || fieldHadDecoration {
            if !Self.attributedMatchesFieldDecoration(field.attributedStringValue, wanted) {
                field.attributedStringValue = NSAttributedString(string: field.stringValue, attributes: fieldTextAttributes)
            }
            fieldHadDecoration = decorated
        }
    }
    /// Applies authored `-exact-control-size` to a field lent to the window's
    /// toolbar or an alert, capturing its pristine size and font on first
    /// override and restoring both when cleared (LLP 1069.011.001 D8).
    func applyLentFieldControlSize() {
        guard pageField != nil, let field else { return }
        let authored = isNativeTextControl ? style["control_size"]?.string : nil
        let sizeChanged = field.applyExactControlSize(authored)
        let fontChanged = field.applyExactControlSizeFont(authored)
        if fontChanged, let editor = field.currentEditor() as? NSTextView, !editor.hasMarkedText(), let font = field.font {
            editor.font = font
        }
        if sizeChanged || fontChanged {
            field.invalidateIntrinsicContentSize()
            if let stack = field.superview as? NSStackView {
                stack.setFrameSize(stack.fittingSize)
            }
            field.needsDisplay = true
        }
    }
    /// A field lent to the toolbar or an alert, which no page chrome styles:
    /// its control size, side and base, its editor's text too (LLP 1001 §1, LLP 1069.011.001 D8).
    func styleLentFieldSide() {
        guard pageField != nil, let field else { return }
        applyLentFieldControlSize()
        syncFieldSide()
        if let editor = field.currentEditor() as? NSTextView, !editor.hasMarkedText() {
            applyBaseDirection(to: editor)
            if editor.alignment != fieldAlignment { editor.alignment = fieldAlignment }
        }
    }
    /// A plain field's paragraph base direction: CSS `direction`, said either
    /// way as Apple text's is (`TextEngine.setBaseDirection`), so no first
    /// strong character picks it (LLP 1001 §1). Where it is unsaid and the
    /// document's text is natural, AppKit's text system resolves each
    /// paragraph itself, as an `NSTextField`'s does (LLP 1060.000 D3).
    var fieldBaseDirection: NSWritingDirection {
        if TextStyle.isNatural(style) { return .natural }
        return style["direction"]?.string == "rtl" ? .rightToLeft : .leftToRight
    }
    var fieldAlignment: NSTextAlignment {
        switch style["text_align"]?.string {
        case "left": return .left
        case "center": return .center
        case "right": return .right
        case "end": return style["direction"]?.string == "rtl" ? .left : .right
        case "start": return style["direction"]?.string == "rtl" ? .right : .left
        case "justify": return .justified
        default: return style["direction"]?.string == "rtl" ? .right : .left // `start`, as the web's
        }
    }
    var fieldTextAttributes: [NSAttributedString.Key: Any] {
        let paragraph = NSMutableParagraphStyle()
        paragraph.alignment = fieldAlignment
        paragraph.baseWritingDirection = fieldBaseDirection
        let ink = field?.textColor ?? NSColor.controlTextColor
        var attrs: [NSAttributedString.Key: Any] = [
            .font: field?.font ?? NSFont.systemFont(ofSize: NSFont.systemFontSize(for: .regular)),
            .foregroundColor: ink,
            .kern: number("letter_spacing"),
            .paragraphStyle: paragraph,
        ]
        attrs.merge(fieldDecorationAttributes(currentColor: ink)) { _, next in next }
        return attrs
    }
    /// Apply or clear composed `text-decoration-*` on an `input`'s active field editor,
    /// preserving selection and skipping while IME text is marked (`unmarkText`,
    /// `controlTextDidChange`, and undo/redo catch up).
    func applyFieldEditorDecoration(to editor: NSTextView) {
        guard !editor.hasMarkedText() else { return }
        editor.showEditorLines(of: drawsFieldLines && editingEditor === editor ? self : nil)
        let wanted = fieldDecorationAttributes(currentColor: fieldInk)
        fieldHadDecoration = !wanted.isEmpty
        let typingMatches = Self.sameFieldDecoration(editor.typingAttributes, wanted)
        let storageMatches = editor.textStorage.map { Self.attributedMatchesFieldDecoration($0, wanted) } ?? true
        guard !typingMatches || !storageMatches else { return }
        let selected = editor.selectedRange()
        let full = NSRange(location: 0, length: editor.string.utf16.count)
        if let storage = editor.textStorage, full.length > 0 {
            storage.beginEditing()
            for key in Self.fieldDecorationKeys { storage.removeAttribute(key, range: full) }
            if !wanted.isEmpty { storage.addAttributes(wanted, range: full) }
            storage.endEditing()
        }
        for key in Self.fieldDecorationKeys { editor.typingAttributes.removeValue(forKey: key) }
        if !wanted.isEmpty { editor.typingAttributes.merge(wanted) { _, next in next } }
        if editor.selectedRange() != selected, NSMaxRange(selected) <= full.length {
            editor.setSelectedRange(selected)
        }
        editor.needsDisplay = true
    }
    func styleFieldEditor(_ editor: NSTextView) {
        editor.insertionPointColor = caretColor
        editor.drawAntialiased(drawsAntialiased)
        // Custom decoration lines draw in `EditorLinesView` over both the session's
        // `FieldEditor` (preserving TextKit 2) and AppKit's secure field editor.
        editor.showEditorLines(of: drawsFieldLines && editingEditor === editor ? self : nil)
        if !editor.hasMarkedText() {
            if isNativeTextControl {
                let selected = editor.selectedRange()
                let full = NSRange(location: 0, length: editor.string.utf16.count)
                let attributes = fieldTextAttributes
                if let storage = editor.textStorage, full.length > 0 {
                    storage.beginEditing()
                    for key in Self.fieldDecorationKeys { storage.removeAttribute(key, range: full) }
                    storage.addAttributes(attributes, range: full)
                    storage.endEditing()
                }
                for key in Self.fieldDecorationKeys { editor.typingAttributes.removeValue(forKey: key) }
                editor.typingAttributes.merge(attributes) { _, next in next }
                fieldHadDecoration = !fieldDecorationAttributes(currentColor: fieldInk).isEmpty
                if editor.selectedRange() != selected, NSMaxRange(selected) <= full.length {
                    editor.setSelectedRange(selected)
                }
                editor.alignment = fieldAlignment
            } else {
                applyFieldEditorDecoration(to: editor)
            }
            applyBaseDirection(to: editor)
            if editor.alignment != fieldAlignment { editor.alignment = fieldAlignment } // its cell's, set while it edits
        }
        applyTextChecking(editor)
    }
    func applyFieldContent(_ op: BatchOp) {
        let box = op.contentRect
        applyKernelContentBox(box, padding: op.contentPadding)
        let cell = box != nil && op.fieldCell == true
        if cell != fieldInCell {
            fieldInCell = cell
            styleNativeField()
            styleTextArea()
            layoutField()
        }
    }
}

/// AppKit draws the scroll view's ring while its document editor owns focus.
final class TextAreaScroll: NSScrollView {
    weak var owner: NodeView?
    override var focusRingMaskBounds: NSRect {
        guard let owner, owner.isNativeTextControl, !owner.outlineNone, !owner.authoredFocusOutline,
              window?.firstResponder === documentView else { return .zero }
        return uncovered(owner.focusRingOffsetBox(in: bounds))
    }
    override func drawFocusRingMask() {
        guard !focusRingMaskBounds.isEmpty, let owner else { return }
        if owner.style["outline_offset"]?.number ?? 0 != 0, let path = owner.focusRingOffsetPath(in: bounds) {
            path.fill()
        } else {
            NSBezierPath(rect: bounds).fill()
        }
    }
    /// With a `resize` grip the vertical scroller ends above the grip's
    /// corner, as Chrome's scrollbar ends above its scroll corner.
    override func tile() {
        super.tile()
        guard let owner, let vertical = verticalScroller, owner.subviews.contains(where: { $0 is ResizeGrip }) else { return }
        let corner = convert(owner.resizeGripFrame, from: owner)
        var frame = vertical.frame
        if isFlipped {
            frame.size.height = max(0, min(frame.maxY, corner.minY) - frame.minY)
        } else {
            let bottom = max(frame.minY, corner.maxY)
            (frame.size.height, frame.origin.y) = (max(0, frame.maxY - bottom), bottom)
        }
        if frame != vertical.frame { vertical.frame = frame }
    }
}
enum FieldClass {
    case plain, secure, search
    init(_ field: NSTextField) { self = field is NSSecureTextField ? .secure : field is NSSearchField ? .search : .plain }
    /// The kernel's `FieldKind` code, which keys `FieldChromeCache`.
    var chromeKind: UInt8 { switch self { case .plain: 0; case .secure: 1; case .search: 2 } }
    /// The class of the field an alert's accessory view holds for an input
    /// of this class: a secure field for a password, a plain one otherwise.
    var lentToAlert: FieldClass { self == .secure ? .secure : .plain }
}

/// A search field's cell, as `FieldCell` (Accessibility.swift): its text in
/// the kernel's content rect (measured from this same class,
/// `FieldChromeCache`), its buttons where AppKit puts them.
final class SearchFieldCell: NSSearchFieldCell {
    /// The input's node is its field's delegate, in the page and in the
    /// window's toolbar alike (LLP 1115.002 D2): there too it edits in the
    /// session's editor, which tells the node of a composition and of a
    /// copy, cut or paste. The rectangles below use the page's content box;
    /// a lent field keeps AppKit's geometry.
    override func fieldEditor(for controlView: NSView) -> NSTextView? {
        ((controlView as? NSTextField)?.delegate as? NodeView)?.presenter?.fieldEditor ?? super.fieldEditor(for: controlView)
    }
    override func drawingRect(forBounds rect: NSRect) -> NSRect {
        fieldNode?.nativeEditorRect(in: rect) ?? super.drawingRect(forBounds: rect)
    }
    override func titleRect(forBounds rect: NSRect) -> NSRect {
        fieldNode?.nativeEditorRect(in: rect) ?? super.titleRect(forBounds: rect)
    }
    override func searchTextRect(forBounds rect: NSRect) -> NSRect {
        fieldNode?.nativeEditorRect(in: rect) ?? super.searchTextRect(forBounds: rect)
    }
    override func select(withFrame rect: NSRect, in controlView: NSView, editor textObj: NSText, delegate: Any?, start selStart: Int, length selLength: Int) {
        let target = fieldNode?.editorRect(for: rect, framed: isBezeled || isBordered) ?? rect
        super.select(withFrame: target, in: controlView, editor: textObj, delegate: delegate, start: selStart, length: selLength)
    }
    override func edit(withFrame rect: NSRect, in controlView: NSView, editor textObj: NSText, delegate: Any?, event: NSEvent?) {
        let target = fieldNode?.editorRect(for: rect, framed: isBezeled || isBordered) ?? rect
        super.edit(withFrame: target, in: controlView, editor: textObj, delegate: delegate, event: event)
    }
    override func drawInterior(withFrame cellFrame: NSRect, in controlView: NSView) {
        drawingAntialiased(node?.drawsAntialiased == true) { super.drawInterior(withFrame: cellFrame, in: controlView) }
        drawFieldLines(withFrame: cellFrame, in: controlView)
    }
    private var node: NodeView? { (controlView as? NSTextField)?.delegate as? NodeView }
    override func accessibilityAttributeNames() -> [NSAccessibility.Attribute] {
        super.accessibilityAttributeNames() + NodeView.ariaAttributes.filter { node?.ariaAttribute($0) != nil }.map { .init(rawValue: $0) }
            + ((controlView as? NSTextField)?.comboOwner != nil ? [.expanded] : [])
    }
    override func accessibilityAttributeValue(_ attribute: NSAccessibility.Attribute) -> Any? {
        if let value = (controlView as? NSTextField)?.comboboxAttribute(attribute) { return value }
        return node?.ariaAttribute(attribute.rawValue) ?? super.accessibilityAttributeValue(attribute)
    }
}

// @ref LLP 1115.002 D2 — a header's search input in the window's toolbar.
// The toolbar's search item holds a field (`NSSearchToolbarItem.searchField`,
// which SwiftUI gives a subclass of its own too), and that field is this
// node's: one of the node's own class with the node its delegate, so its
// value, its editing, its focus and every event are the input's as in the
// page. It is made here and never styled by the page, so the item draws
// and places it as its own. The page's field waits in the node meanwhile.
extension NodeView {
    /// Whether this input has a field the window's toolbar can host: a
    /// native search field. One the author draws (`appearance: none`) is
    /// theirs to draw. What decides that a header holding it is the bar's
    /// is exactly what `lendFieldToBar` then answers.
    var lendsFieldToBar: Bool { wantedFieldClass == .search && (pageField != nil ? field is NSSearchField : field is SearchField) }
    /// This search input's field for the window's toolbar, the node's own
    /// while it is there.
    func lendFieldToBar() -> NSSearchField? {
        guard lendsFieldToBar else { return nil }
        if pageField != nil { return field as? NSSearchField }
        guard let page = field as? SearchField else { return nil }
        let bar = SearchField(frame: .zero)
        (bar as NSTextField).delegate = self
        bar.formatter = TextInputFormatter(self)
        bar.stringValue = page.stringValue
        bar.isEnabled = page.isEnabled
        bar.isEditable = page.isEditable
        pageField = page
        field = bar
        syncFieldSide()
        return bar
    }
    /// A prompt's field for its alert's accessory view (AlertsMac.swift), lent
    /// as the toolbar's search field is: of the input's own kind, the node its
    /// delegate and its editor the session's, AppKit's to draw and place.
    func lendFieldToAlert() -> NSTextField? {
        guard pageField == nil, let page = field else { return nil }
        let lent = makeAlertField(like: page)
        pageField = page
        field = lent
        syncFieldSide()
        syncBarField()
        return lent
    }
    /// A field for an alert's accessory view, of the class this input's
    /// type wants there, holding what `field` holds.
    func makeAlertField(like field: NSTextField) -> NSTextField {
        let lent: NSTextField = wantedFieldClass.lentToAlert == .secure ? SecureField(frame: .zero) : Field(frame: .zero)
        lent.delegate = self
        lent.formatter = TextInputFormatter(self)
        lent.stringValue = field.stringValue
        lent.isEnabled = field.isEnabled
        lent.isEditable = field.isEditable
        lent.contentType = field.contentType // `autocomplete` (LLP 1102 §3.6)
        lent.cell?.isScrollable = true
        lent.cell?.wraps = false
        lent.cell?.usesSingleLineMode = true
        return lent
    }
    /// The page has its field again, holding what the toolbar's or the
    /// alert's held, in the page's look, which was not written meanwhile.
    func reclaimLentField() {
        guard let page = pageField else { return }
        if let bar = field, page.stringValue != bar.stringValue { page.stringValue = bar.stringValue }
        (field, pageField) = (page, nil)
        applyStyle(style)
        applyProps(set: [:], clear: [])
    }
    /// What the page says of the field the toolbar hosts: its control size,
    /// placeholder and names. Everything else of it is AppKit's.
    func syncBarField() {
        guard pageField != nil, let bar = field else { return }
        if !(bar is NSSearchField) || bar.window != nil { applyLentFieldControlSize() }
        if let words = props["placeholder"], !words.isEmpty, bar.placeholderString != words { bar.placeholderString = words }
        if bar.accessibilityIdentifier() != props["testId"] ?? "" { bar.setAccessibilityIdentifier(props["testId"]) }
        if bar.accessibilityLabel() != authoredLabel { bar.setAccessibilityLabel(authoredLabel) }
    }
    /// AppKit's `controlSize` on a native single-line field, for `layout <id>`.
    var fieldControlSizeObservation: String? {
        guard let field, isNativeTextControl else { return nil }
        return field.controlSize.exactName
    }
}

extension NodeView {
    /// The field for an input: `NSSecureTextField` for `type="password"`
    /// (the web's masking), `NSSearchField` for a native `type="search"`, a
    /// plain one otherwise; the same delegate, borderless, the node paints
    /// its own box.
    func makeField(_ kind: FieldClass) -> NSTextField {
        let f: NSTextField = switch kind {
        case .secure: SecureField(frame: .zero)
        case .search: SearchField(frame: .zero)
        case .plain: Field(frame: .zero)
        }
        f.isBordered = false
        f.isBezeled = false
        f.drawsBackground = false
        f.backgroundColor = .clear
        (f.cell as? NSTextFieldCell)?.drawsBackground = false
        f.focusRingType = .none
        f.isEditable = true
        f.isSelectable = true
        f.delegate = self
        f.formatter = TextInputFormatter(self)
        f.cell?.isScrollable = true
        f.cell?.wraps = false
        f.cell?.usesSingleLineMode = true
        return f
    }

    package func applyPlaceholder(_ f: NSTextField) {
        if pageField != nil { return syncBarField() }
        let text = props["placeholder"] ?? ""
        let font = f.font ?? NSFont.systemFont(ofSize: NSFont.systemFontSize)
        if text.isEmpty {
            keepingEditing(f) { f.placeholderAttributedString = nil; f.placeholderString = nil }
            return
        }
        // Not `placeholderTextColor`: that tracks the window's appearance, so
        // a white field in a dark app (the night) paints a light placeholder
        // and it vanishes. Mute this field's text color — the web's
        // `input::placeholder` (`#3c3c434c` on black type).
        // An authored `::placeholder` colour wins, its alpha its own (LLP 1104 D3).
        let ink = placeholderColor ?? (isNativeTextControl ? ThemeRoles.color("placeholder", in: self, or: NSColor.placeholderTextColor) : (f.textColor ?? SystemColor.canvasText).withAlphaComponent(0.30))
        var attrs: [NSAttributedString.Key: Any] = [.font: font, .foregroundColor: ink]
        attrs.merge(fieldDecorationAttributes(currentColor: ink)) { _, next in next }
        let words = NSAttributedString(string: text, attributes: attrs)
        if f.placeholderAttributedString != words { keepingEditing(f) { f.placeholderAttributedString = words } }
    }

}

func bareFieldMask(_ field: NSTextField) -> NSRect? {
    guard let owner = field.fieldOwner else { return nil }
    if !owner.isNativeTextControl || owner.fieldGround != nil {
        let box = owner.focusRingOffsetBox(in: owner.bounds)
        return box.isEmpty ? .zero : field.convert(box, from: owner)
    }
    guard let offset = owner.style["outline_offset"]?.number, offset != 0 else { return nil }
    return owner.focusRingOffsetBox(in: field.bounds)
}
func drawBareFieldMask(_ field: NSTextField) -> Bool {
    guard let owner = field.fieldOwner else { return false }
    if !owner.isNativeTextControl || owner.fieldGround != nil {
        guard let path = owner.focusRingOffsetPath(in: owner.bounds) else { return true }
        let origin = field.convert(NSPoint.zero, from: owner)
        NSGraphicsContext.saveGraphicsState()
        (AffineTransform(translationByX: origin.x, byY: origin.y) as NSAffineTransform).concat()
        path.fill()
        NSGraphicsContext.restoreGraphicsState()
        return true
    }
    guard let offset = owner.style["outline_offset"]?.number, offset != 0 else { return false }
    if let path = owner.focusRingOffsetPath(in: field.bounds) { path.fill() }
    return true
}
/// An input's press, from its field or its editor (`tracksPointer`).
func pressingField(_ owner: Any?, _ event: NSEvent, _ editor: NSView, _ track: () -> Void) {
    guard let node = owner as? NodeView else { return track() }
    if node.pressesUntracked(editor, event) { return }
    guard let fields = node.presenter?.fieldSelections else { return node.tracksPointer(event, track) }
    fields.pressing(node, event) { node.tracksPointer(event, track) }
}
/// The field editor selects the whole value as it takes a field, which is
/// no `select` of the person's; a selection a script set while the field
/// had no focus is shown instead (x2apps codeedit #2).
func focused(_ delegate: NSTextFieldDelegate?, _ become: () -> Bool) -> Bool {
    let owner = delegate as? NodeView, selections = owner?.presenter?.fieldSelections
    let ok = selections?.quietly(become) ?? become()
    if ok, let owner { selections?.focused(owner) }
    if ok { owner?.showFieldFocus(true) }
    // The window's one field editor still has the last field's checking.
    if ok, let owner, let editor = owner.field?.currentEditor() as? NSTextView { owner.styleFieldEditor(editor) }
    if ok, let owner { owner.presenter?.focus(owner.id) }
    return ok
}

extension SecureField {
    func trackTransformedPress(_ event: NSEvent, owner: NodeView) {
        guard let window else { return }
        if currentEditor() == nil { _ = window.makeFirstResponder(self) }
        guard let editor = currentEditor() as? NSTextView else { return }
        func index(for windowPoint: NSPoint) -> Int {
            let local = editor.convert(owner.local(windowPoint), from: owner)
            return min((editor.string as NSString).length, editor.characterIndexForInsertion(at: local))
        }
        let anchor = index(for: event.locationInWindow)
        if event.clickCount >= 3 {
            editor.setSelectedRange(editor.selectionRange(forProposedRange: NSRange(location: anchor, length: 0), granularity: .selectByParagraph))
        } else if event.clickCount == 2 {
            editor.setSelectedRange(editor.selectionRange(forProposedRange: NSRange(location: anchor, length: 0), granularity: .selectByWord))
        } else if event.modifierFlags.contains(.shift) {
            let cur = editor.selectedRange()
            let base = anchor < cur.location ? NSMaxRange(cur) : cur.location
            editor.setSelectedRange(NSRange(location: min(base, anchor), length: abs(anchor - base)))
        } else {
            editor.setSelectedRange(NSRange(location: anchor, length: 0))
        }
        let dragAnchor = editor.selectedRange()
        window.trackEvents(matching: [.leftMouseDragged, .leftMouseUp], timeout: NSEvent.foreverDuration, mode: .eventTracking) { next, stop in
            guard let next else { stop.pointee = true; return }
            if next.type == .leftMouseDragged {
                let at = index(for: next.locationInWindow)
                let start = min(dragAnchor.location, at), end = max(NSMaxRange(dragAnchor), at)
                editor.setSelectedRange(NSRange(location: start, length: end - start))
            } else if next.type == .leftMouseUp {
                stop.pointee = true
            }
        }
    }
}
#endif
