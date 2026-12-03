// @ref LLP 1069.001 D5 — `input type="date|time|datetime-local"` is an
// `NSDatePicker`, a text field and stepper, formatted in the reported
// locale. HTML's values carry no zone, so the picker reads and writes them
// at UTC and never converts; an edit is HTML's `input` then `change`. The
// bound value is written into it when it changes or the control's own action
// commits it (LLP 1069.001 D4), as the web build writes
// an input's `value` and this host a select's or a text field's: an action
// that has not written it yet (a `send` whose reply is in flight) leaves the
// person's choice showing, where it used to clear it (x2apps kanban2 #5).
#if os(macOS)
import AppKit
import ExactKit

extension ControlHost {
    func makeDate(_ kind: String) -> NSControl {
        let picker = DateField()
        picker.datePickerStyle = .textFieldAndStepper
        picker.datePickerElements = kind == "date" ? .yearMonthDay : kind == "time" ? .hourMinute : [.yearMonthDay, .hourMinute]
        picker.timeZone = DateValue.utc
        picker.isBezeled = true
        return picker
    }

    func configureDate(_ picker: NSDatePicker, _ owner: NodeView) {
        guard let field = picker as? DateField else { return }
        let kind = kinds[owner.id] ?? "date"
        let min = owner.props["min"], max = owner.props["max"]
        if field.authoredBounds.min != min { picker.minDate = min.flatMap { DateValue.parse(kind, $0) } }
        if field.authoredBounds.max != max { picker.maxDate = max.flatMap { DateValue.parse(kind, $0) } }
        field.authoredBounds = (min, max)
        let bound = owner.props["value"] ?? ""
        let value = DateValue.parse(kind, bound)
        field.owner = owner
        field.placeholder = DateValue.placeholder(owner.props)
        let written = writtenValues.remove(owner.id) != nil
        guard written || field.applied != bound else { return }
        field.applied = bound
        field.empty = value == nil
        if let value, picker.dateValue != value {
            picker.dateValue = value
        }
    }

    /// What it shows, in HTML's format: `""` while empty.
    func shownDate(_ picker: NSDatePicker, _ kind: String) -> String {
        (picker as? DateField)?.empty == true ? "" : DateValue.format(kind, picker.dateValue)
    }

    func dateChanged(_ picker: NSDatePicker) {
        let id = UInt32(picker.tag)
        guard presenter.views[id] != nil, let kind = kinds[id] else { return }
        (picker as? DateField)?.empty = false
        deliver(id, DateValue.format(kind, picker.dateValue), input: true, change: true)
        if let owner = presenter.views[id] { configureDate(picker, owner) }
    }

    /// The agent's `type <id> <value>` (D9): the value an edit reports, in
    /// HTML's format; the runner holds it to the format and `min`/`max`.
    func typeDate(_ picker: NSDatePicker, _ node: NodeView, _ text: String) -> [String: Any] {
        let kind = kinds[node.id] ?? "date"
        // An empty value clears it, as deleting every segment does on the web.
        guard text.isEmpty || DateValue.parse(kind, text) != nil else {
            return ["error": "\"\(text)\" is not a \(kind) value (HTML's format, as 2026-09-27, 14:30 or 2026-09-27T14:30)"]
        }
        if let date = DateValue.parse(kind, text) { picker.dateValue = date }
        (picker as? DateField)?.empty = text.isEmpty
        deliver(node.id, text, input: true, change: true)
        if let owner = presenter.views[node.id] { configureDate(picker, owner) }
        // What it shows, as the web's reply says: the choice, or what the
        // action wrote over it.
        let shown = (picker as? DateField)?.empty == true ? "" : DateValue.shown(kind, typed: text, picker.dateValue)
        return ["typed": Int(node.id), "value": shown, "delivery": "host-activation", "native": "control"]
    }
}

/// HTML's empty date, time or datetime, where an `NSDatePicker`, which
/// always holds a date, showed its reference date, 1/1/2001 (x2apps kanban
/// F23): the field's own text is clear, and it draws its author's
/// `placeholder` in the placeholder colour or, with none, no words at all
/// (LLP 1115.000 D13.1; it had drawn Chrome's `mm/dd/yyyy`). Editing an
/// empty one starts at now; typing, an arrow or Return accepts that value.
final class DateCellMac: NSDatePickerCell {
    override func accessibilityAttributeValue(_ attribute: NSAccessibility.Attribute) -> Any? {
        if attribute == .enabled, (controlView as? NSControl)?.ariaUnavailableFromNode == true { return false }
        return super.accessibilityAttributeValue(attribute)
    }
}

final class DateField: NSDatePicker {
    override class var cellClass: AnyClass? { get { DateCellMac.self } set {} }
    override func accessibilityAttributeValue(_ attribute: NSAccessibility.Attribute) -> Any? {
        if attribute == .enabled, ariaUnavailableFromNode { return false }
        return super.accessibilityAttributeValue(attribute)
    }
    weak var owner: NodeView?
    override var acceptsFirstResponder: Bool { owner?.acceptsNativeValueFocus(self) == true }
    override var canBecomeKeyView: Bool { acceptsFirstResponder && owner?.tabbable == true }
    private var sentAction = false
    override func sendAction(_ action: Selector?, to target: Any?) -> Bool {
        sentAction = true
        return super.sendAction(action, to: target)
    }
    override func keyDown(with event: NSEvent) {
        guard acceptsFirstResponder else { return }
        if owner?.nativeValueTab(event, control: self) == true { return }
        let wasEmpty = empty
        sentAction = false
        super.keyDown(with: event)
        // AppKit sends no action when a key accepts the value already shown.
        // An action that clears the field must not cause a second report.
        guard wasEmpty, empty, !sentAction,
              event.modifierFlags.intersection([.command, .control, .option]).isEmpty else { return }
        let chars = event.characters ?? ""
        if chars.rangeOfCharacter(from: .decimalDigits) != nil || ["\r", "\u{3}", "\u{F700}", "\u{F701}", "\u{F702}", "\u{F703}"].contains(chars) {
            _ = sendAction(action, to: target)
        }
    }
    /// The author's `placeholder`, "" when there is none.
    var placeholder = "" { didSet { if placeholder != oldValue, empty { needsDisplay = true } } }
    /// The bound value last written into it (`configureDate`).
    var applied: String?
    /// The author's `min` and `max` last written into it; a new picker has neither. Each is written again only
    /// when it changes, so a bound a hatch set holds through a batch that leaves it alone.
    var authoredBounds: (min: String?, max: String?) = (nil, nil)
    var empty = false { didSet { if empty != oldValue { refresh() } } }
    private var editing: Bool {
        guard let responder = window?.firstResponder as? NSView else { return false }
        return responder === self || responder.isDescendant(of: self)
    }
    private func refresh() {
        textColor = empty && !editing ? .clear : .controlTextColor
        needsDisplay = true
    }
    override func becomeFirstResponder() -> Bool {
        guard acceptsFirstResponder, super.becomeFirstResponder() else { return false }
        if empty {
            dateValue = DateValue.initial(owner?.props["type"] ?? "date", minimum: minDate, maximum: maxDate)
        }
        refresh()
        owner?.focusEntered()
        return true
    }
    override func resignFirstResponder() -> Bool {
        guard super.resignFirstResponder() else { return false }
        owner?.focusLeft()
        DispatchQueue.main.async { [weak self] in self?.refresh() }
        return true
    }
    override func draw(_ dirtyRect: NSRect) {
        super.draw(dirtyRect)
        guard empty, !editing else { return }
        let attributes: [NSAttributedString.Key: Any] = [.font: font ?? .systemFont(ofSize: NSFont.systemFontSize),
                                                         .foregroundColor: NSColor.placeholderTextColor]
        let height = placeholder.size(withAttributes: attributes).height
        placeholder.draw(at: NSPoint(x: 4, y: (bounds.height - height) / 2), withAttributes: attributes)
    }
    override func accessibilityValue() -> Any? { empty ? "" : super.accessibilityValue() }
    override func mouseDown(with event: NSEvent) { if !contextClicked(event) { super.mouseDown(with: event) } }
}
#endif
