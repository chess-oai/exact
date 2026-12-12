// @ref LLP 1069.001 D5 — `input type="date|time|datetime-local"` is a
// `UIDatePicker` in its compact style: the value in place, the calendar or
// wheel on a tap, formatted in the reported locale. HTML's values carry no
// zone, so the picker reads and writes them at UTC and never converts; a
// choice is HTML's `input` then `change`. The bound value is written into it
// when it changes, as the web build writes an input's `value`: an action
// that has not written it yet (a `send` whose reply is in flight) leaves the
// person's choice showing (x2apps kanban2 #5).
#if os(iOS)
import UIKit
import ExactKit

extension ControlHost {
    func makeDate(_ kind: String) -> UIControl {
        let picker = BoundDatePicker()
        picker.host = self
        picker.preferredDatePickerStyle = .compact
        picker.datePickerMode = kind == "date" ? .date : kind == "time" ? .time : .dateAndTime
        picker.timeZone = DateValue.utc
        picker.addTarget(self, action: #selector(dateChanged(_:)), for: .valueChanged)
        picker.addTarget(self, action: #selector(dateBegan(_:)), for: .editingDidBegin)
        picker.addTarget(self, action: #selector(dateEnded(_:)), for: .editingDidEnd)
        picker.addTarget(picker, action: #selector(BoundDatePicker.openEmpty), for: .touchUpInside)
        return picker
    }

    /// What a tap requires once its own callback has run (`activate`): the
    /// focus handler may have replaced, detached, hidden or disabled the picker.
    private func canAcceptDate(_ picker: UIDatePicker, _ owner: NodeView) -> Bool {
        presenter.views[owner.id] === owner && controls[owner.id] === picker && picker.window != nil
            && !sequence(first: picker as UIView, next: \.superview).contains(where: \.isHidden)
            && picker.isEnabled && !owner.disabled && !owner.inert
    }

    /// The compact picker opens its calendar or wheel: the press's focus
    /// decision, as a press elsewhere makes it, so the text editing under way
    /// ends and the keyboard does not stay behind the popover (LLP 1116.019 D5),
    /// in UIKit's search results too, as there its popover puts the keys away.
    /// UIKit presents its picker just after, whatever the focus handler did: one
    /// that empties the field leaves it on a value that cannot then be chosen (QUEUE.md).
    @objc func dateBegan(_ picker: UIDatePicker) {
        guard let owner = presenter.views[UInt32(picker.tag)] else { return }
        owner.focusForPress(target: owner, presents: true)?.dispatched()
    }

    /// The compact picker's calendar or wheel closed (UIKit's or Exact's): the field loses the focus its opening gave it.
    @objc func dateEnded(_ picker: UIDatePicker) {
        guard let owner = presenter.views[UInt32(picker.tag)], controls[owner.id] === picker else { return }
        if owner.isFirstResponder { _ = owner.resignFirstResponder() } else { presenter.blur(owner.id) }
    }

    /// Opens Exact's popover for an empty field. The picker's targets hear
    /// `.editingDidBegin` before it, on which `dateBegan` makes the press's
    /// focus decision, and `.editingDidEnd` once it closes, as around UIKit's.
    func beginEmptyDate(_ picker: BoundDatePicker) -> Bool {
        guard let owner = presenter.views[UInt32(picker.tag)], canAcceptDate(picker, owner) else { return false }
        picker.sendActions(for: .editingDidBegin)
        guard canAcceptDate(picker, owner), let kind = kinds[owner.id] else { picker.sendActions(for: .editingDidEnd); return false }
        // The wall clock within the bounds is what it opens on; a focus handler may have filled the field meanwhile.
        if picker.empty { picker.setDate(DateValue.initial(kind, minimum: picker.minimumDate, maximum: picker.maximumDate), animated: false) }
        guard picker.presentEmptyPopover() else { picker.sendActions(for: .editingDidEnd); return false }
        return true
    }

    /// A day chosen in Exact's calendar, or a time confirmed with Done, reaches
    /// the picker's targets as UIKit's choice does: `dateChanged` and a hatch's, once each.
    func emptyDateChosen(_ picker: BoundDatePicker, _ day: Date) {
        guard let owner = presenter.views[UInt32(picker.tag)], canAcceptDate(picker, owner) else { return }
        picker.setDate(day, animated: false)
        presenter.personAct { picker.sendActions(for: .valueChanged) }
    }

    /// Exact's popover closed: the picker's targets hear `.editingDidEnd`, on which `dateEnded` blurs the field.
    func emptyDateEnded(_ picker: BoundDatePicker) {
        picker.sendActions(for: .editingDidEnd)
    }

    func configureDate(_ picker: UIDatePicker, _ owner: NodeView) {
        let kind = kinds[owner.id] ?? "date"
        assign(picker, \.tintColor, owner.ownTintColor("accent_color"))
        let min = owner.props["min"], max = owner.props["max"]
        if let boundPicker = picker as? BoundDatePicker {
            if boundPicker.authoredBounds.min != min {
                assign(picker, \.minimumDate, min.flatMap { DateValue.parse(kind, $0) })
            }
            if boundPicker.authoredBounds.max != max {
                assign(picker, \.maximumDate, max.flatMap { DateValue.parse(kind, $0) })
            }
            boundPicker.authoredBounds = (min, max)
        } else {
            assign(picker, \.minimumDate, min.flatMap { DateValue.parse(kind, $0) })
            assign(picker, \.maximumDate, max.flatMap { DateValue.parse(kind, $0) })
        }
        let bound = owner.props["value"] ?? ""
        (picker as? BoundDatePicker)?.placeholder = DateValue.placeholder(owner.props)
        var wrote = false
        defer {
            if let picker = picker as? BoundDatePicker, picker.emptyPopover != nil {
                if canAcceptDate(picker, owner) { picker.syncEmptyPopover(written: wrote) } else { picker.dismissEmptyPopover() }
            }
        }
        if let picker = picker as? BoundDatePicker {
            let written = writtenValues.remove(owner.id) != nil
            guard written || picker.applied != bound else { return }
            picker.applied = bound
        }
        let value = DateValue.parse(kind, bound)
        // No date is a state a picker cannot show: it is recorded, and read
        // back as "" until a value is applied or chosen.
        (picker as? BoundDatePicker)?.value = value
        wrote = value != nil
        if let value, picker.date != value {
            picker.setDate(value, animated: false)
        }
    }

    @objc func dateChanged(_ picker: UIDatePicker) {
        let id = UInt32(picker.tag)
        guard presenter.views[id] != nil, let kind = kinds[id] else { return }
        // The formatted date can resize even when the action writes no bound value.
        defer { sync(contents: false, changed: [id]) }
        (picker as? BoundDatePicker)?.value = picker.date
        deliver(id, DateValue.format(kind, picker.date), input: true, change: true)
        if let owner = presenter.views[id] { configureDate(picker, owner) }
    }

    /// The agent's `type <id> <value>` (D9): the value a pick reports, in
    /// HTML's format; the runner holds it to the format and `min`/`max`.
    func typeDate(_ picker: UIDatePicker, _ node: NodeView, _ text: String) -> [String: Any] {
        let kind = kinds[node.id] ?? "date"
        // An empty value clears it, as deleting every segment does on the web.
        guard text.isEmpty || DateValue.parse(kind, text) != nil else {
            return ["error": "\"\(text)\" is not a \(kind) value (HTML's format, as 2026-09-27, 14:30 or 2026-09-27T14:30)"]
        }
        let typed = DateValue.parse(kind, text)
        if let typed { picker.setDate(typed, animated: false) }
        if let picker = picker as? BoundDatePicker {
            picker.value = typed
            if typed != nil { picker.syncEmptyPopover(written: true) }
        }
        deliver(node.id, text, input: true, change: true)
        if let owner = presenter.views[node.id] { configureDate(picker, owner) }
        sync(contents: false, changed: [node.id])
        // What it shows, as the web's reply says: the choice, or what the
        // action wrote over it.
        let shown = (picker as? BoundDatePicker)?.empty == true ? "" : DateValue.shown(kind, typed: text, picker.date)
        return ["typed": Int(node.id), "value": shown, "delivery": "host-activation", "native": "control"]
    }
}

/// Exact's popover for an empty field, which ends once however it ends: a
/// tap outside, Done, or a dismissal from code, which UIKit tells no delegate of.
final class EmptyDatePopover: UIViewController {
    var onDisappear: (() -> Void)?
    /// The tint above the field as the popover opened, before UIKit dimmed the views behind it.
    var restingTint: UIColor?
    /// What is presented: this controller, or the navigation controller whose bar holds a time's Done.
    var shown: UIViewController { navigationController ?? self }
    override func viewDidDisappear(_ animated: Bool) {
        super.viewDidDisappear(animated)
        let shown = shown
        if shown.isBeingDismissed || shown.presentingViewController == nil || shown.presentingViewController?.isBeingDismissed == true { onDisappear?() }
    }
}

/// A picker that knows the bound value last written into it (`configureDate`).
/// HTML's empty date, time or datetime is a state a `UIDatePicker`, which
/// always holds a date, cannot show: it showed today (bench t7-wizard,
/// 2026-10-08). Its own content is masked out, still taking the tap that
/// opens Exact's popover, under the platform's pill, in the same system
/// fill, which holds the author's `placeholder` in the placeholder colour
/// and, with none, no words at all (LLP 1115.000 D13.1): a date format there
/// (Chrome's `mm/dd/yyyy`, or the locale's own) is a browser's empty field
/// drawn on a control that has none. The pill is layers, not a view, so it
/// takes no touch and no part in Auto Layout or the picker's measured size.
/// UIKit's compact picker cannot open empty, and sends no `valueChanged` for
/// the value it opens on, so an empty field opens Exact's popover instead
/// (expo/exact#3327): for a date, a calendar with no day chosen, where a tap
/// on a day is the choice; for a time or datetime, UIKit's picker, where Done is.
final class BoundDatePicker: UIDatePicker, UIPopoverPresentationControllerDelegate, UICalendarSelectionSingleDateDelegate {
    var applied: String?
    /// The author's `min` and `max` last written into it; a new picker has neither. Each is written again only
    /// when it changes, so a bound a hatch set holds through a batch that leaves it alone.
    var authoredBounds: (min: String?, max: String?) = (nil, nil)
    /// The author's `placeholder`, "" when there is none.
    var placeholder = "" { didSet { if placeholder != oldValue, empty { setNeedsLayout() } } }
    /// The field's value as HTML's input holds it, applied or chosen, or nil for
    /// none, which the picker's own `date` cannot say. UIKit holds `date` within
    /// the bounds: a bound moved past the value leaves `date` on the bound.
    var value: Date? {
        didSet {
            guard (value == nil) != (oldValue == nil) else { return }
            setNeedsLayout()
            if value != nil { filled() }
        }
    }
    /// No date. A tap, or VoiceOver's activation, then opens Exact's popover, not UIKit's.
    var empty: Bool { value == nil }
    weak var host: ControlHost?
    private(set) weak var emptyPopover: EmptyDatePopover?
    override func hitTest(_ point: CGPoint, with event: UIEvent?) -> UIView? {
        super.hitTest(point, with: event).map { empty ? self : $0 }
    }
    override func willMove(toWindow newWindow: UIWindow?) {
        super.willMove(toWindow: newWindow)
        if newWindow == nil { dismissEmptyPopover() }
    }
    /// Opens Exact's popover for an empty field: a tap on the field, or VoiceOver's activation.
    @objc @discardableResult func openEmpty() -> Bool {
        empty && emptyPopover == nil && host?.beginEmptyDate(self) == true
    }
    /// Presents the popover from the controller that shows the picker, in a window, where neither it nor a
    /// container of it presents or is in a transition: UIKit drops a presentation from one being dismissed, untold.
    func presentEmptyPopover() -> Bool {
        guard emptyPopover == nil, let owner = ViewPresentation.controller(for: self, fallbackToWindow: true), owner.viewIfLoaded?.window != nil,
              !sequence(first: owner, next: \.parent).contains(where: { $0.presentedViewController != nil || $0.isBeingPresented || $0.isBeingDismissed })
        else { return false }
        let pop = EmptyDatePopover(), shown: UIViewController
        if datePickerMode == .date {
            let calendarView = UICalendarView()
            calendarView.selectionBehavior = UICalendarSelectionSingleDate(delegate: self)
            pop.view = calendarView
            shown = pop
        } else {
            // What UIKit's compact picker opens on a tap: a time's wheels, or a datetime's calendar above its time.
            let picker = UIDatePicker()
            (picker.preferredDatePickerStyle, picker.datePickerMode) = (datePickerMode == .time ? .wheels : .inline, datePickerMode)
            picker.addAction(UIAction { [weak self] _ in self?.syncEmptyPopover() }, for: .valueChanged)
            pop.view = picker
            pop.edgesForExtendedLayout = [] // below the bar, which a picker does not scroll under
            pop.navigationItem.rightBarButtonItem = UIBarButtonItem(barButtonSystemItem: .done, target: self, action: #selector(confirmEmpty))
            shown = UINavigationController(rootViewController: pop)
        }
        pop.onDisappear = { [weak self, weak pop] in if let self, let pop { self.endEmptyPopover(pop) } }
        shown.modalPresentationStyle = .popover
        if let popover = shown.popoverPresentationController { (popover.delegate, popover.sourceView, popover.sourceRect) = (self, self, bounds) }
        emptyPopover = pop
        syncEmptyPopover(opening: true)
        pop.preferredContentSize = pop.view.systemLayoutSizeFitting(CGSize(width: 320, height: 0),
            withHorizontalFittingPriority: .required, verticalFittingPriority: .fittingSizeLevel)
        owner.present(shown, animated: true)
        return true
    }
    var emptyCalendar: UICalendarView? { emptyPopover?.view as? UICalendarView }
    var emptySelection: UICalendarSelectionSingleDate? { emptyCalendar?.selectionBehavior as? UICalendarSelectionSingleDate }
    /// A time's or datetime's picker, whose value Done commits.
    var emptyPicker: UIDatePicker? { emptyPopover?.view as? UIDatePicker }
    /// A time's range wraps at midnight where `max` is before `min`, as HTML's and the runner's do.
    private var wraps: Bool { datePickerMode == .time && minimumDate.flatMap { minimum in maximumDate.map { $0 < minimum } } == true }
    /// Whether HTML takes `date` within the bounds: a datetime whose `max` is before its `min` takes none.
    private func admits(_ date: Date) -> Bool {
        let after = minimumDate.map { date >= $0 } ?? true, before = maximumDate.map { date <= $0 } ?? true
        return wraps ? after || before : after && before
    }
    /// UIKit's range for the bounds, which a `max` before `min` narrows to `min`. With no `max` it ends where
    /// UIKit's does, at `.distantFuture`, unless `min` or `showing` is later, which UIKit's inline picker throws
    /// on or holds at that end: then at the web's last day, 275760-09-13, or at the later of the two past it.
    private func days(showing date: Date? = nil) -> DateInterval {
        let start = minimumDate ?? .distantPast, latest = max(start, date ?? start)
        let end = maximumDate ?? (latest > .distantFuture ? max(latest, Date(timeIntervalSince1970: 8.64e12)) : .distantFuture)
        return DateInterval(start: start, end: max(start, end))
    }
    /// Names `calendar` in the picker's locale when a hatch sets a calendar other than the locale's own,
    /// matching UIKit's inline `UIDatePicker` (`en_US@calendar=japanese` so month headings include the era).
    private func calendarLocale(for calendar: Calendar) -> Locale {
        let base = locale ?? .autoupdatingCurrent
        guard calendar.identifier != base.calendar.identifier else { return base }
        var components = Locale.Components(locale: base)
        components.calendar = calendar.identifier
        let parts = Locale.components(fromIdentifier: Locale(components: components).identifier)
        return Locale(identifier: Locale.identifier(fromComponents: parts))
    }

    /// What the popover shows, written here alone: the picker's calendar, locale (with the calendar's identifier
    /// when a hatch overrides it), time zone, minute interval and rounding to it, UIKit's range for its bounds, the field's
    /// accent as the picker takes it, but by `restingTint` where it names the tint, which UIKit dims. A calendar
    /// shows the field's day where its range and bounds hold one, else none; a time's picker shows the field's time
    /// as it opens (`beginEmptyDate`) and as the app writes one or the agent types one (`written`), and otherwise
    /// keeps what the person turns to.
    func syncEmptyPopover(opening: Bool = false, written: Bool = false) {
        assert(!written || value != nil, "a value written into the field is a date")
        guard let pop = emptyPopover, let owner = host?.presenter.views[UInt32(tag)] else { return }
        var calendar = calendar ?? .autoupdatingCurrent
        if let timeZone { calendar.timeZone = timeZone }
        if opening { pop.restingTint = owner.superview?.tintColor }
        let accent = owner.style["accent_color"], resting = pop.restingTint
        pop.shown.view.tintColor = accent?.namesTint == true ? accent?.channels(dark: owner.drawsDark, contrast: owner.drawsHighContrast,
            elevated: owner.drawsElevated, tint: resting).map(TextEngine.color) ?? resting : owner.ownTintColor("accent_color") ?? resting
        if let picker = emptyPicker {
            assign(picker, \.calendar, self.calendar)
            assign(picker, \.locale, locale)
            assign(picker, \.timeZone, timeZone)
            assign(picker, \.roundsToMinuteInterval, roundsToMinuteInterval)
            assign(picker, \.minuteInterval, minuteInterval)
            // A wrapping time's wheel turns through the whole day, and Done takes only what the range holds.
            let shown = opening || written ? value ?? date : picker.date
            Self.show(shown, on: picker, within: wraps ? nil : days(showing: shown))
            pop.navigationItem.rightBarButtonItem?.isEnabled = admits(picker.date)
            return
        }
        guard let calendarView = emptyCalendar, let selection = emptySelection else { return }
        let days = self.days()
        assign(calendarView, \.calendar, calendar)
        assign(calendarView, \.locale, calendarLocale(for: calendar))
        assign(calendarView, \.timeZone, timeZone)
        assign(calendarView, \.availableDateRange, days)
        let day = value.flatMap { days.contains($0) && admits($0) ? calendar.startOfDay(for: $0) : nil }
        let month = calendar.dateComponents([.era, .year, .month, .day], from: day ?? min(max(date, days.start), days.end))
        if opening { calendarView.visibleDateComponents = month }
        guard selection.selectedDate.flatMap(calendar.date(from:)) != day else { return }
        selection.setSelected(day.map { _ in month }, animated: false)
        if day != nil { calendarView.visibleDateComponents = month }
    }
    /// Shows `date`, held within `range`, on `picker`, bounded by `range` or, where it is nil, not at all. UIKit's
    /// inline picker throws where a bound or a date set alone leaves its calendar on a month outside its range,
    /// or its range ending before it starts. After a narrowing it reads back its date within the range but keeps
    /// the one it held, which a widening turns it to. So the date read back is written, the bounds widen to take
    /// in the new date, which is written, and then close to `range` around it, never moving it.
    private static func show(_ date: Date, on picker: UIDatePicker, within range: DateInterval?) {
        let date = range.map { min(max(date, $0.start), $0.end) } ?? date
        guard picker.date != date || picker.minimumDate != range?.start || picker.maximumDate != range?.end else { return }
        picker.date = picker.date
        if date < picker.minimumDate ?? .distantPast { picker.minimumDate = date }
        if date > picker.maximumDate ?? .distantFuture { picker.maximumDate = date }
        picker.date = date
        picker.minimumDate = range?.start
        picker.maximumDate = range?.end
    }
    /// Done: the time shown is the person's choice, the current one included. UIKit's picker shows no seconds,
    /// and its inline one, held below a lowered `max`, reads back none. So where it shows the minute of the field's
    /// value held within the bounds, Done takes that value to the second: no change where the field holds it,
    /// else the bound it was held on.
    @objc func confirmEmpty() {
        guard let picker = emptyPicker, admits(picker.date) else { return }
        let minute = { (date: Date) in (date.timeIntervalSinceReferenceDate / 60).rounded(.down) }
        let held = value.map { wraps ? $0 : min(max($0, minimumDate ?? $0), maximumDate ?? $0) }
        let choice = held.flatMap { admits($0) && minute($0) == minute(picker.date) ? $0 : nil } ?? picker.date
        if choice != value { host?.emptyDateChosen(self, choice) }
        dismissEmptyPopover()
    }
    /// Closes the popover from code. It ends as it disappears, once UIKit has given back the focus it took.
    func dismissEmptyPopover() {
        guard let pop = emptyPopover else { return }
        guard let presenting = pop.shown.presentingViewController else { return endEmptyPopover(pop) }
        if !pop.shown.isBeingDismissed, !presenting.isBeingDismissed { presenting.dismiss(animated: true) }
    }
    private func endEmptyPopover(_ pop: EmptyDatePopover) {
        guard emptyPopover === pop else { return }
        emptyPopover = nil
        host?.emptyDateEnded(self)
    }
    func adaptivePresentationStyle(for controller: UIPresentationController, traitCollection: UITraitCollection) -> UIModalPresentationStyle { .none }
    /// No deselection, as UIKit's default, and no day where `max` is before `min`, which HTML's date has no value for.
    /// UIKit offers no day outside the calendar's range, which the bounds give (`days`).
    func dateSelection(_ selection: UICalendarSelectionSingleDate, canSelectDate components: DateComponents?) -> Bool {
        components != nil && (minimumDate.flatMap { minimum in maximumDate.map { minimum <= $0 } } ?? true)
    }
    func dateSelection(_ selection: UICalendarSelectionSingleDate, didSelectDate components: DateComponents?) {
        if let components, let day = emptyCalendar?.calendar.date(from: components) { host?.emptyDateChosen(self, day) }
        syncEmptyPopover()
    }
    private let pill = CALayer(), words = CATextLayer()
    /// Exact's elements VoiceOver reads while the picker is empty, one for
    /// each of UIKit's, kept while that element lives so VoiceOver's cursor
    /// stays on one (`EmptyDateElement`).
    private var standIns: [EmptyDateElement] = []
    /// What UIKit declares as the picker's elements, before any of Exact's
    /// stand in; UIKit's answer may ask this picker again meanwhile.
    private var readingDeclared = false
    private func declared() -> [NSObject] {
        readingDeclared = true
        defer { readingDeclared = false }
        return declaredElements(super.accessibilityElements, count: super.accessibilityElementCount(), at: { super.accessibilityElement(at: $0) })
    }
    private func emptyElements() -> [EmptyDateElement] {
        let natives = nativeAccessibilityElements(declared: declared())
        standIns = natives.map { native in standIns.first { $0.native === native } ?? EmptyDateElement(standingFor: native, in: self) }
        return standIns
    }
    /// Inside a placed canvas child, UIKit's parts are stood in for at the
    /// frames the surface draws them at (PlacedAccessibilityIOS.swift).
    private let placedParts = PlacedStandIns()
    /// Exact's elements, when any stand in for UIKit's.
    private func ownElements() -> [UIAccessibilityElement]? {
        if readingDeclared { return nil }
        if empty { return emptyElements() }
        return placedParts.elements(of: self, declared: declared)
    }
    override var accessibilityElements: [Any]? {
        get { ownElements() ?? super.accessibilityElements }
        set { super.accessibilityElements = newValue }
    }
    override func accessibilityElementCount() -> Int { ownElements()?.count ?? super.accessibilityElementCount() }
    override func accessibilityElement(at index: Int) -> Any? {
        guard let elements = ownElements() else { return super.accessibilityElement(at: index) }
        return elements.indices.contains(index) ? elements[index] : nil
    }
    override func index(ofAccessibilityElement element: Any) -> Int {
        guard let elements = ownElements() else { return super.index(ofAccessibilityElement: element) }
        return elements.firstIndex { $0 === element as AnyObject } ?? NSNotFound
    }
    /// A choice ends the empty state while VoiceOver's cursor may be on one
    /// of Exact's elements, which then go: the cursor moves to UIKit's.
    private func filled() {
        let focused = standIns.first { $0.accessibilityElementIsFocused() }?.native
        standIns = []
        guard let focused, window != nil else { return }
        layoutIfNeeded() // UIKit's elements shown again
        UIAccessibility.post(notification: .layoutChanged, argument: focused)
    }
    private static let nothing = "exact.empty-date"
    override func layoutSubviews() {
        super.layoutSubviews()
        // UIKit rebuilds its content as the mode or date changes, so the
        // mask is renewed here. A mask that shows nothing hides today's date
        // whole and takes no part in hit testing, so a tap still opens the
        // calendar. (It had been faded to 2%, which iOS 26's glass label
        // still showed: a ghost of today's date under the placeholder.)
        for view in subviews {
            // Its elements too, which Exact's stand for (`accessibilityElements`),
            // so VoiceOver's touch finds those and not today's date.
            if empty, view.layer.mask?.name != Self.nothing {
                let mask = CALayer()
                mask.name = Self.nothing
                view.layer.mask = mask
                view.accessibilityElementsHidden = true
            } else if !empty, view.layer.mask?.name == Self.nothing {
                view.layer.mask = nil
                view.accessibilityElementsHidden = false
            }
        }
        CATransaction.begin(); CATransaction.setDisableActions(true)
        defer { CATransaction.commit() }
        guard empty else { pill.removeFromSuperlayer(); return }
        if pill.superlayer !== layer {
            pill.zPosition = 1
            pill.addSublayer(words)
            words.alignmentMode = .center
            words.truncationMode = .end
            layer.addSublayer(pill)
        }
        let frame = subviews.map(\.frame).reduce(CGRect.null) { $0.union($1) }
        pill.frame = frame.isNull ? bounds : frame
        pill.cornerRadius = min(pill.frame.height / 2, 8)
        pill.backgroundColor = UIColor.tertiarySystemFill.resolvedColor(with: traitCollection).cgColor
        let font = UIFont.preferredFont(forTextStyle: .body, compatibleWith: traitCollection)
        words.string = placeholder
        words.font = font
        words.fontSize = font.pointSize
        words.foregroundColor = ThemeRoles.color("placeholder", in: self, or: UIColor.placeholderText).resolvedColor(with: traitCollection).cgColor
        words.contentsScale = window?.screen.scale ?? traitCollection.displayScale
        words.frame = CGRect(x: 0, y: (pill.bounds.height - font.lineHeight) / 2, width: pill.bounds.width, height: font.lineHeight)
    }
    override func traitCollectionDidChange(_ previous: UITraitCollection?) {
        super.traitCollectionDidChange(previous)
        if empty { setNeedsLayout() }
    }
    /// The pill as shown, for a test: its words and its frame.
    var placeholderShown: (text: String, frame: CGRect)? {
        pill.superlayer === layer ? ((words.string as? String) ?? "", pill.frame) : nil
    }
    override var accessibilityValue: String? {
        get { empty ? placeholder : super.accessibilityValue }
        set { super.accessibilityValue = newValue }
    }
}

extension DateValue {
    /// What a picker shows as HTML's value: "" while it holds no date.
    static func shown(_ kind: String, _ picker: UIDatePicker) -> String {
        (picker as? BoundDatePicker)?.empty == true ? "" : format(kind, picker.date)
    }
}
#endif
