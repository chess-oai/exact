#if os(iOS)
import UIKit
import XCTest
@testable import ExactKit
@testable import ExactControls

/// HTML's empty date field on iOS (bench t7-wizard, 2026-10-08; LLP
/// 1115.000 D13.1): a `UIDatePicker` always holds a date, so while the bound
/// value is "" its content is masked under the platform's pill, which holds
/// the author's `placeholder` and, with none, no words: never today's date,
/// and never a browser's `mm/dd/yyyy`. It still takes the tap that opens it.
/// UIKit, so a simulator runs it: bun host/apple/build.mjs --test --ios
final class DatesIOSTests: XCTestCase {
    /// `sendActions(for:)` reaches the picker's target through the
    /// application, which the bare XCTest agent does not have: there it
    /// sends nothing, so these run hosted.
    static let actions = "UIKit sends a control's actions through the app, which only a hosted run has"

    /// UIKit's compact picker opening on a field (`.editingDidBegin`) writes
    /// nothing: not the value it shows for an empty one, nor a filled one's.
    func testOpeningUIKitsPickerWritesNothing() throws {
        guard hostedWindowScene() != nil else { throw missing("scene", Self.actions) }
        let p = Presenter()
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 400))
        defer { window.isHidden = true; p.onControlValue = nil }
        p.viewport.frame = window.bounds
        window.addSubview(p.viewport)
        window.makeKeyAndVisible()
        var values: [String] = []
        p.onControlValue = { _, value, _, _ in values.append(value) }
        for (i, kind) in ["date", "time", "datetime-local"].enumerated() {
            let id = i + 1
            let value = kind == "date" ? "2026-11-12" : kind == "time" ? "14:30" : "2026-11-12T14:30"
            p.apply(wireBatch([
                ["op": "create", "id": id, "kind": "control",
                 "props": ["type": kind, "value": "", "min": value, "max": value], "handlers": ["input", "change"], "style": [:]],
                ["op": "roots", "ids": Array(1...id)],
                ["op": "frame", "id": id, "x": 20, "y": 20 + 40 * i, "w": 300, "h": 34],
            ]))
            let picker = try XCTUnwrap(p.controls.controls[UInt32(id)] as? BoundDatePicker)
            XCTAssertNotNil(picker.window)
            picker.sendActions(for: .editingDidBegin)
            XCTAssertEqual(values, [], "an empty \(kind) writes nothing until the person chooses")
            XCTAssertTrue(picker.empty)
            p.apply(wireBatch([["op": "props", "id": id, "set": ["value": value]]]))
            picker.sendActions(for: .editingDidBegin)
            XCTAssertEqual(values, [], "opening a filled \(kind) sends no change")
            XCTAssertEqual(DateValue.shown(kind, picker), value)
        }
    }

    func testEmptyDateValuesReachTheElementsVoiceOverActuallyReads() throws {
        guard Presenter.axRuntimeLoaded else { throw missing("accessibility", "UIKit's accessibility runtime is not loaded") }
        let p = Presenter()
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 400))
        defer { window.isHidden = true }
        p.viewport.frame = window.bounds
        window.addSubview(p.viewport)
        window.makeKeyAndVisible()
        var ops: [[String: Any]] = [["op": "create", "id": 1, "kind": "view"]]
        for (i, kind) in ["date", "time", "datetime-local"].enumerated() {
            let id = i + 2
            ops += [["op": "create", "id": id, "kind": "control", "props": ["type": kind, "value": "", "placeholder": "Add a date", "testId": kind]],
                ["op": "frame", "id": id, "x": 20, "y": 20 + 60 * i, "w": 300, "h": 34]]
        }
        ops += [["op": "children", "id": 1, "ids": [2, 3, 4]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 400, "h": 400]]
        p.apply(wireBatch(ops))
        window.layoutIfNeeded()
        func elements(_ id: Int) -> [[String: Any]] {
            (p.axElements(roots: [p.viewport])["elements"] as? [[String: Any]] ?? []).filter { ($0["id"] as? UInt32) == UInt32(id) }
        }
        for id in 2...4 {
            let rows = elements(id)
            XCTAssertFalse(rows.isEmpty, "the native picker is exposed")
            XCTAssertTrue(rows.allSatisfy { $0["value"] as? String == "Add a date" }, "\(rows)")
            // Exact's own elements say it, standing for UIKit's, whose classes
            // are their own: public API, no runtime subclass.
            let picker = try XCTUnwrap(p.controls.controls[UInt32(id)] as? BoundDatePicker)
            let standIns = try XCTUnwrap(picker.accessibilityElements as? [EmptyDateElement])
            XCTAssertEqual(standIns.count, rows.count)
            for element in standIns {
                let native = try XCTUnwrap(element.native)
                XCTAssertFalse(NSStringFromClass(type(of: native)).hasPrefix("ExactEmptyDate_"))
                XCTAssertNotEqual(native.accessibilityValue, "Add a date", "UIKit's element is left as it is")
                XCTAssertEqual(element.accessibilityLabel, native.accessibilityLabel)
                XCTAssertEqual(element.accessibilityTraits, native.accessibilityTraits)
                XCTAssertEqual(element.accessibilityFrame, native.accessibilityFrame)
                XCTAssertEqual(element.accessibilityActivationPoint, native.accessibilityActivationPoint, "VoiceOver's tap lands on UIKit's content")
            }
        }
        p.apply(wireBatch([["op": "props", "id": 2, "set": ["placeholder": "Choose a day"]]]))
        window.layoutIfNeeded()
        XCTAssertEqual(elements(2).compactMap { $0["value"] as? String }, ["Choose a day"])
        p.apply(wireBatch([["op": "props", "id": 2, "clear": ["placeholder"]]]))
        window.layoutIfNeeded()
        XCTAssertEqual(elements(2).count, 1)
        XCTAssertTrue(elements(2).allSatisfy { $0["value"] == nil }, "no placeholder means no date value")
        p.apply(wireBatch([["op": "props", "id": 2, "set": ["value": "2026-01-02"]]]))
        window.layoutIfNeeded()
        let dateRows = elements(2)
        XCTAssertFalse(dateRows.isEmpty)
        XCTAssertTrue(dateRows.allSatisfy { ($0["value"] as? String)?.contains("2026") == true }, "a bound date restores UIKit's value: \(dateRows)")
        p.apply(wireBatch([["op": "props", "id": 2, "set": ["value": "", "placeholder": "Add again"]]]))
        window.layoutIfNeeded()
        XCTAssertEqual(elements(2).compactMap { $0["value"] as? String }, ["Add again"])
        let picker = try XCTUnwrap(p.controls.controls[2] as? UIDatePicker)
        picker.setDate(try XCTUnwrap(DateValue.parse("date", "2026-01-02")), animated: false)
        picker.sendActions(for: .valueChanged)
        window.layoutIfNeeded()
        XCTAssertTrue(elements(2).allSatisfy { ($0["value"] as? String)?.contains("2026") == true }, "a user choice restores UIKit's value")
    }

    func testDateTimeAndDatetimeAlignTheirCompactControlWithinTheAuthoredWidth() throws {
        let p = Presenter(), window = UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 400))
        defer { window.isHidden = true }
        p.viewport.frame = window.bounds; window.addSubview(p.viewport); window.makeKeyAndVisible()
        for (i, kind) in ["date", "time", "datetime-local"].enumerated() {
            let id = i + 1
            p.apply(wireBatch([
                ["op": "create", "id": id, "kind": "control", "props": ["type": kind], "style": [:]],
                ["op": "roots", "ids": Array(1...id)],
                ["op": "frame", "id": id, "x": 20.0, "y": Double(i * 80), "w": 340.0, "h": 60.0],
            ]))
            let control = try XCTUnwrap(p.controls.controls[UInt32(id)] as? UIDatePicker)
            for (alignment, direction, edge) in [("left", "ltr", "left"), ("right", "ltr", "right"),
                                                 ("start", "rtl", "right"), ("end", "rtl", "left"), ("center", "ltr", "center")] {
                p.apply(wireBatch([["op": "style", "id": id, "style": ["text_align": alignment, "direction": direction, "written": ["text_align"]]]]))
                let owner = try XCTUnwrap(p.views[UInt32(id)]), box = owner.contentBox()
                let x = edge == "left" ? box.minX : edge == "right" ? box.maxX - control.frame.width : box.midX - control.frame.width / 2
                XCTAssertEqual(control.frame.minX, x, accuracy: 0.5, "\(kind) \(alignment) \(direction)")
                XCTAssertEqual(control.frame.midY, box.midY, accuracy: 0.5)
            }
        }
    }

    func testAnEmptyDateShowsItsAuthorsPlaceholderOrNoWordsNeverToday() throws {
        let p = Presenter()
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 400))
        defer { window.isHidden = true }
        p.viewport.frame = window.bounds
        window.addSubview(p.viewport)
        window.makeKeyAndVisible()
        // Two empty dates as a batch gives them: one with a placeholder.
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "props": ["id": "page"]],
            ["op": "create", "id": 2, "kind": "control", "props": ["type": "date", "value": ""], "handlers": ["change"], "style": [:]],
            ["op": "create", "id": 3, "kind": "control", "props": ["type": "date", "value": "", "placeholder": "Add a date"], "handlers": ["change"], "style": [:]],
            ["op": "children", "id": 1, "ids": [2, 3]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 400.0],
            ["op": "frame", "id": 2, "x": 20.0, "y": 20.0, "w": 160.0, "h": 34.0],
            ["op": "frame", "id": 3, "x": 20.0, "y": 80.0, "w": 160.0, "h": 34.0],
        ]))
        let bare = try XCTUnwrap(p.controls.controls[2] as? BoundDatePicker), said = try XCTUnwrap(p.controls.controls[3] as? BoundDatePicker)
        bare.layoutIfNeeded(); said.layoutIfNeeded()
        XCTAssertEqual(try XCTUnwrap(bare.placeholderShown, "an empty picker shows its pill").text, "", "with no placeholder, no words: not a date format")
        // No words at all: across the pill's middle every pixel is the
        // pill's fill, with nothing of today's date under it.
        let pill = try XCTUnwrap(bare.placeholderShown).frame
        let format = UIGraphicsImageRendererFormat(); format.scale = 1; format.opaque = true
        let drawn = UIGraphicsImageRenderer(bounds: bare.bounds, format: format).image { context in
            UIColor.white.setFill(); context.fill(bare.bounds)
            bare.layer.render(in: context.cgContext)
        }
        let cg = try XCTUnwrap(drawn.cgImage), w = cg.width, h = cg.height
        var data = [UInt8](repeating: 0, count: w * h * 4)
        let bitmap = try XCTUnwrap(CGContext(data: &data, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4, space: CGColorSpaceCreateDeviceRGB(),
                                             bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        bitmap.draw(cg, in: CGRect(x: 0, y: 0, width: w, height: h))
        var seen = Set<[UInt8]>()
        for y in [Int(pill.midY) - 3, Int(pill.midY), Int(pill.midY) + 3] where y >= 0 && y < h {
            for x in Int(pill.minX + 10)..<Int(pill.maxX - 10) where x >= 0 && x < w { seen.insert(Array(data[(y * w + x) * 4..<(y * w + x) * 4 + 4])) }
        }
        XCTAssertEqual(seen.count, 1, "one colour across the pill: \(seen)")
        XCTAssertTrue(seen.allSatisfy { CapturePixels.opaque($0, at: 0) }, "the pill's fill is opaque")
        XCTAssertNotEqual(seen.first, [255, 255, 255, 255], "the pill's fill, not the page")
        XCTAssertEqual(try XCTUnwrap(said.placeholderShown).text, "Add a date", "the author's placeholder, in the platform's pill")
        // The words follow the prop, and go with it.
        p.apply(wireBatch([["op": "props", "id": 3, "set": ["placeholder": "No date"], "clear": []]]))
        said.layoutIfNeeded()
        XCTAssertEqual(said.placeholderShown?.text, "No date")
        p.apply(wireBatch([["op": "props", "id": 3, "set": [:], "clear": ["placeholder"]]]))
        said.layoutIfNeeded()
        XCTAssertEqual(said.placeholderShown?.text, "")

        let picker = try XCTUnwrap(p.controls.makeDate("date") as? BoundDatePicker)
        picker.locale = Locale(identifier: "en_US")
        picker.frame = CGRect(x: 20, y: 140, width: 160, height: 34)
        window.addSubview(picker)
        picker.value = picker.date
        picker.layoutIfNeeded()
        let fitted = picker.systemLayoutSizeFitting(UIView.layoutFittingCompressedSize)
        picker.value = nil
        picker.layoutIfNeeded()
        let shown = try XCTUnwrap(picker.placeholderShown, "an empty picker shows its pill")
        XCTAssertEqual(shown.text, "", "no words of Exact's own")
        XCTAssertGreaterThan(shown.frame.width, 0, "the pill has a size")
        XCTAssertGreaterThan(shown.frame.height, 0)
        XCTAssertEqual(picker.systemLayoutSizeFitting(UIView.layoutFittingCompressedSize), fitted,
                       "the placeholder takes no part in the picker's measured size")
        XCTAssertEqual(picker.accessibilityValue, picker.placeholder, "VoiceOver hears the placeholder")
        XCTAssertFalse(picker.subviews.isEmpty)
        for view in picker.subviews {
            XCTAssertNotNil(view.layer.mask, "today's date is masked out whole")
            XCTAssertTrue(view.alpha == 1 && !view.isHidden, "and its content stays in place under the mask")
        }
        let middle = CGPoint(x: picker.bounds.midX, y: picker.bounds.midY)
        XCTAssertTrue(picker.hitTest(middle, with: nil) === picker, "a tap on the pill opens Exact's calendar, not UIKit's")
        XCTAssertEqual(DateValue.shown("date", picker), "", "the value it reports is HTML's empty one")
        picker.value = picker.date
        picker.layoutIfNeeded()
        XCTAssertNil(picker.placeholderShown, "a value takes the pill away")
        XCTAssertTrue(picker.subviews.allSatisfy { $0.layer.mask == nil }, "and shows the picker's own content")
        let hit = try XCTUnwrap(picker.hitTest(middle, with: nil), "a tap on a filled date lands in the picker")
        XCTAssertTrue(hit !== picker && hit.isDescendant(of: picker), "on UIKit's own content, which opens its calendar")
    }
}

/// An empty date's calendar (expo/exact#3327; LLP 1115.000 D13.1): a
/// `UICalendarView` with no day selected, which writes nothing until a day is
/// chosen, today included, and shows what UIKit's own picker would.
extension DatesIOSTests {
    /// A window whose root controller presents the popover, showing empty
    /// fields 2 and 3 of `type`, the second hearing `blur`, in `en_US`.
    private func emptyDates(_ scene: UIWindowScene, _ handlers: [String], type: String = "date", session: ExactSession? = nil) throws -> (Presenter, UIWindow) {
        let host = UIViewController(), window = UIWindow(windowScene: scene), p = session?.presenter ?? Presenter()
        window.rootViewController = host
        window.makeKeyAndVisible()
        p.viewport.frame = host.view.bounds
        host.view.addSubview(p.viewport)
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "control", "props": ["type": type, "value": ""], "handlers": handlers, "style": [:]],
            ["op": "create", "id": 3, "kind": "control", "props": ["type": type, "value": ""], "handlers": handlers + ["blur"], "style": [:]],
            ["op": "children", "id": 1, "ids": [2, 3]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": Double(window.bounds.width), "h": Double(window.bounds.height)],
            ["op": "frame", "id": 2, "x": 24, "y": 120, "w": 200, "h": 44],
            ["op": "frame", "id": 3, "x": 24, "y": 180, "w": 200, "h": 44],
        ]))
        for id: UInt32 in [2, 3] { try XCTUnwrap(p.controls.controls[id] as? BoundDatePicker).locale = Locale(identifier: "en_US") }
        return (p, window)
    }

    private func waitForPopover(_ picker: BoundDatePicker, open: Bool) {
        waitFor(open ? "the popover to present" : "the popover to close", cap: 15) {
            guard let shown = picker.emptyPopover?.shown else { return !open && picker.window?.rootViewController?.presentedViewController == nil }
            return open && shown.presentingViewController != nil && !shown.isBeingPresented && shown.transitionCoordinator == nil
        }
        waitForMainQueue()
    }

    /// Today on the wall clock, as HTML writes it and as a picker at UTC holds it, read apart from Exact.
    private func wallToday() throws -> (value: String, date: Date) {
        var calendar = Calendar(identifier: .gregorian)
        let day = calendar.dateComponents([.year, .month, .day], from: Date())
        calendar.timeZone = try XCTUnwrap(TimeZone(identifier: "UTC"))
        let value = String(format: "%04d-%02d-%02d", try XCTUnwrap(day.year), try XCTUnwrap(day.month), try XCTUnwrap(day.day))
        return (value, try XCTUnwrap(calendar.date(from: day)))
    }

    /// A colour's channels (0–255) as `view` draws it.
    private func rgb(_ color: UIColor?, in view: UIView) -> [CGFloat] {
        var (r, g, b, a) = (CGFloat(0), CGFloat(0), CGFloat(0), CGFloat(0))
        _ = color?.resolvedColor(with: view.traitCollection).getRed(&r, green: &g, blue: &b, alpha: &a)
        return [r, g, b, a].map { ($0 * 255).rounded() }
    }

    /// UIKit drops a presentation from a controller being dismissed, untold, and from one whose
    /// container is, though that controller is not itself being dismissed: an empty date there
    /// opens no calendar, its targets hear the end, and the field blurs instead of keeping focus.
    func testAnEmptyDateInASheetBeingDismissedOpensNoCalendar() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", Self.actions) }
        let (p, window) = try emptyDates(scene, ["focus"])
        defer { (p.onFocus, p.onBlur) = (nil, nil); window.rootViewController?.dismiss(animated: false); window.isHidden = true }
        let picker = try XCTUnwrap(p.controls.controls[3] as? BoundDatePicker), owner = try XCTUnwrap(p.views[3]), home = try XCTUnwrap(p.viewport.superview)
        var log: [String] = []
        p.onFocus = { log.append("focus \($0)") }
        p.onBlur = { log.append("blur \($0)") }
        for (event, name) in [(UIControl.Event.editingDidBegin, "began"), (.editingDidEnd, "ended")] {
            picker.addAction(UIAction { _ in log.append(name) }, for: event)
        }
        for contained in [false, true] {
            let content = UIViewController(), sheet = contained ? UINavigationController(rootViewController: content) : content
            window.rootViewController?.present(sheet, animated: false)
            waitFor("the sheet to present") { sheet.presentingViewController != nil && !sheet.isBeingPresented }
            content.view.addSubview(p.viewport)
            log.removeAll()
            sheet.dismiss(animated: true)
            XCTAssertTrue(sheet.isBeingDismissed && picker.window != nil)
            XCTAssertEqual(content.isBeingDismissed, !contained, "a controller in a navigation controller is not itself being dismissed")
            XCTAssertFalse(picker.openEmpty(), "\(sheet)")
            XCTAssertNil(picker.emptyPopover)
            XCTAssertFalse(owner.isFirstResponder, "a refused calendar presentation must not leave the field focused")
            XCTAssertEqual(log, ["focus 3", "began", "blur 3", "ended"])
            waitFor("the sheet to close") { window.rootViewController?.presentedViewController == nil }
            home.addSubview(p.viewport)
        }
        // Also when the controller is already presenting another controller.
        let blocker = UIViewController()
        window.rootViewController?.present(blocker, animated: false)
        waitFor("the blocker to present") { blocker.presentingViewController != nil && !blocker.isBeingPresented }
        log.removeAll()
        XCTAssertFalse(picker.openEmpty(), "a presenting controller cannot open the calendar")
        XCTAssertNil(picker.emptyPopover)
        XCTAssertFalse(owner.isFirstResponder, "a presenting blocker must not leave the field focused")
        XCTAssertEqual(log, ["focus 3", "began", "blur 3", "ended"])
    }

    /// Closing a filled date, time, or datetime picker's compact popover sends `.editingDidEnd`
    /// and blurs the field, without disturbing focus moved elsewhere before it closed.
    func testClosingAFilledDateBlursTheField() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", Self.actions) }
        for (kind, value) in [("date", "2026-11-12"), ("time", "14:30"), ("datetime-local", "2026-11-12T14:30")] {
            let (p, window) = try emptyDates(scene, ["focus"], type: kind)
            defer { (p.onFocus, p.onBlur) = (nil, nil); window.isHidden = true }
            p.apply(wireBatch([
                ["op": "props", "id": 2, "set": ["value": value]],
                ["op": "props", "id": 3, "set": ["value": value]],
            ]))
            let picker = try XCTUnwrap(p.controls.controls[3] as? BoundDatePicker)
            let owner = try XCTUnwrap(p.views[3]), other = try XCTUnwrap(p.views[2])
            XCTAssertFalse(picker.empty)
            var log: [String] = []
            p.onFocus = { log.append("focus \($0)") }
            p.onBlur = { log.append("blur \($0)") }
            picker.sendActions(for: .editingDidBegin)
            XCTAssertTrue(owner.isFirstResponder, "\(kind) takes focus when opened")
            XCTAssertEqual(log, ["focus 3"], kind)
            picker.sendActions(for: .editingDidEnd)
            XCTAssertFalse(owner.isFirstResponder, "\(kind) resigns focus when closed")
            XCTAssertEqual(log, ["focus 3", "blur 3"], kind)
            // If focus moved to another control before `.editingDidEnd`, closing the old picker does not blur the new one.
            log.removeAll()
            picker.sendActions(for: .editingDidBegin)
            other.becomeFirstResponder()
            picker.sendActions(for: .editingDidEnd)
            XCTAssertTrue(other.isFirstResponder, "\(kind) must not blur another focused control")
            XCTAssertEqual(log, ["focus 3", "blur 3", "focus 2"], kind)
        }
    }

    /// The calendar draws in the field's tint as UIKit gave it before dimming it: in a sheet, whose
    /// presenter's views UIKit dims (the session's viewport among them), and under a theme's `AccentColor`.
    func testAnEmptyDatesCalendarDrawsInTheFieldsTint() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", Self.actions) }
        let (p, window) = try emptyDates(scene, [])
        func theme(_ roles: [String: Any]) {
            _ = ThemeRoles.apply(wireBatch([["op": "roles", "roles": roles]]).ops[0], root: p.root)
            p.applyThemeTint()
        }
        defer { theme([:]); window.rootViewController?.dismiss(animated: false); window.isHidden = true }
        let picker = try XCTUnwrap(p.controls.controls[2] as? BoundDatePicker), node = try XCTUnwrap(p.views[1]), sheet = UIViewController()
        let home = try XCTUnwrap(node.superview)
        func opens(_ row: String, closed: () -> Bool) {
            let tint = rgb(picker.tintColor, in: picker)
            XCTAssertTrue(picker.openEmpty(), row)
            waitForPopover(picker, open: true)
            XCTAssertEqual(rgb(picker.emptyCalendar?.tintColor, in: picker), tint, row)
            picker.dismissEmptyPopover()
            waitFor("the calendar to close") { picker.emptyPopover == nil && closed() }
        }
        window.rootViewController?.present(sheet, animated: false)
        waitFor("the sheet to present") { sheet.presentingViewController != nil && !sheet.isBeingPresented }
        sheet.view.addSubview(node)
        XCTAssertEqual(p.viewport.tintAdjustmentMode, .dimmed, "UIKit dims the views behind the sheet")
        opens("in a sheet") { sheet.presentedViewController == nil }
        sheet.dismiss(animated: false)
        waitFor("the sheet to close") { window.rootViewController?.presentedViewController == nil && p.viewport.tintAdjustmentMode != .dimmed }
        home.addSubview(node)
        theme(["AccentColor": [0, 200, 0, 255]])
        XCTAssertEqual(rgb(picker.tintColor, in: picker), [0, 200, 0, 255], "the field takes the theme's AccentColor")
        opens("under a theme") { window.rootViewController?.presentedViewController == nil }
    }

    /// The issue's app, by touch: opening an empty field and closing it
    /// untouched writes nothing, and a field hearing `blur` hears one. Today
    /// can be chosen, another day after it, and a second tap on the chosen
    /// day sends nothing and leaves it selected; a month turned is no choice.
    /// A time's or datetime's Done writes the time its picker shows.
    func testAnEmptyFieldStaysEmptyUntilAChoiceByTouch() throws {
        guard ProcessInfo.processInfo.environment["EXACT_TOUCH_PORT"] != nil else { throw missing("touch", "the calendar's days take a system touch") }
        guard let scene = hostedWindowScene() else { throw missing("scene", Self.actions) }
        let touch = try TouchRunner(self), (p, window) = try emptyDates(scene, ["input", "change"])
        defer {
            touch.connection.cancel(); (p.onFocus, p.onBlur, p.onControlValue) = (nil, nil, nil)
            window.rootViewController?.dismiss(animated: false); window.isHidden = true
        }
        var log: [String] = []
        p.onFocus = { log.append("focus \($0)") }
        p.onBlur = { log.append("blur \($0)") }
        p.onControlValue = { id, value, input, change in
            XCTAssertTrue(input && change, "one input and one change")
            log.append("\(id) \(value)")
            p.apply(wireBatch([["op": "props", "id": id, "set": ["value": value]]]))
        }
        touch.waitForWindow(window)
        func tap(_ point: CGPoint) throws {
            var request = try TouchRunner.aim(point, in: window)
            request["op"] = "tap"
            XCTAssertEqual(try touch.ask(request)["done"] as? Bool, true)
            waitForMainQueue()
        }
        func button(_ named: ([String: Any]) -> Bool) throws -> CGPoint {
            let tree = try touch.ask(["op": "tree", "max": 400])["elements"] as? [[String: Any]] ?? []
            let found = try XCTUnwrap(tree.first { $0["type"] as? String == "Button" && named($0) }, "\(tree)")
            let frame = try XCTUnwrap(found["frame"] as? [Double])
            return CGPoint(x: frame[0] + frame[2] / 2, y: frame[1] + frame[3] / 2)
        }
        func day(_ date: Date) throws -> CGPoint {
            let format = DateFormatter()
            (format.locale, format.timeZone, format.dateFormat) = (Locale(identifier: "en_US"), DateValue.utc, "MMMM d")
            return try button { ($0["label"] as? String ?? "").hasSuffix(", \(format.string(from: date))") }
        }
        func open(_ picker: BoundDatePicker) throws {
            try tap(picker.convert(CGPoint(x: picker.bounds.midX, y: picker.bounds.midY), to: window))
            waitForPopover(picker, open: true)
        }
        func close(_ picker: BoundDatePicker) throws {
            let view = try XCTUnwrap(picker.emptyPopover?.shown.view), shown = view.convert(view.bounds, to: window)
            let safe = window.bounds.inset(by: window.safeAreaInsets).insetBy(dx: 20, dy: 20)
            try tap(try XCTUnwrap([CGPoint(x: safe.midX, y: safe.maxY), CGPoint(x: safe.midX, y: safe.minY)].first { !shown.insetBy(dx: -20, dy: -20).contains($0) }))
            waitForPopover(picker, open: false)
        }
        let date = try XCTUnwrap(p.controls.controls[2] as? BoundDatePicker), heard = try XCTUnwrap(p.controls.controls[3] as? BoundDatePicker)
        for picker in [date, heard] {
            try open(picker)
            XCTAssertEqual(log, [], "opening writes nothing")
            XCTAssertNil(picker.emptySelection?.selectedDate, "and selects no day")
            try close(picker)
            XCTAssertEqual(log, picker === heard ? ["blur 3"] : [], "closing untouched writes nothing")
            XCTAssertEqual(p.views[picker === heard ? 3 : 2]?.props["value"], "")
            XCTAssertTrue(picker.empty)
        }
        // A field cleared from another month opens on today's.
        log.removeAll()
        p.apply(wireBatch([["op": "props", "id": 2, "set": ["value": "2020-01-15"]]]))
        p.apply(wireBatch([["op": "props", "id": 2, "set": ["value": ""]]]))
        var wall = try wallToday()
        try open(date)
        // If midnight passed as it opened, it may show a month other than today's: once more, which cannot straddle another.
        if try wallToday().value != wall.value { try close(date); wall = try wallToday(); try open(date) }
        let (todayValue, today) = wall
        try tap(try day(today))
        waitFor("today to be chosen", cap: 5) { log == ["2 \(todayValue)"] }
        try tap(try day(today))
        XCTAssertEqual(log, ["2 \(todayValue)"], "a second tap on the chosen day sends nothing")
        var utc = Calendar(identifier: .gregorian)
        utc.timeZone = DateValue.utc
        XCTAssertEqual(date.emptySelection?.selectedDate.flatMap(utc.date(from:)).map { DateValue.format("date", $0) }, todayValue, "and leaves it selected")
        let other = try XCTUnwrap(utc.date(byAdding: .day, value: todayValue.hasSuffix("-01") ? 1 : -1, to: today))
        try tap(try day(other))
        waitFor("another day to be chosen", cap: 5) { log.count == 2 }
        XCTAssertEqual(log, ["2 \(todayValue)", "2 \(DateValue.format("date", other))"])
        try close(date)
        log.removeAll()
        p.apply(wireBatch([["op": "props", "id": 2, "set": ["value": ""]]]))
        try open(date)
        try tap(try button { $0["identifier"] as? String == "DatePicker.NextMonth" })
        try close(date)
        XCTAssertEqual(log, [], "a month turned is no choice")
        XCTAssertTrue(date.empty)
        // With `max` before `min` HTML's date has no value: the one day shown takes no choice.
        p.apply(wireBatch([["op": "props", "id": 2, "set": ["min": "2027-03-10", "max": "2027-02-15"]]]))
        try open(date)
        try tap(try day(XCTUnwrap(date.minimumDate)))
        try close(date)
        XCTAssertEqual(log, [], "a day after `max` is no choice")
        XCTAssertTrue(date.empty)
        // With no `max`, a day after a `min` past `.distantFuture`, where UIKit's range ends, can be chosen.
        p.apply(wireBatch([["op": "props", "id": 2, "set": ["min": "5000-01-01"], "clear": ["max"]]]))
        try open(date)
        try tap(try day(XCTUnwrap(DateValue.parse("date", "5000-01-02"))))
        waitFor("a day after `min` to be chosen", cap: 5) { log == ["2 5000-01-02"] }
        try close(date)
        p.apply(wireBatch([
            ["op": "create", "id": 4, "kind": "control", "props": ["type": "time", "value": ""], "handlers": ["input", "change"], "style": [:]],
            ["op": "create", "id": 5, "kind": "control", "props": ["type": "datetime-local", "value": ""], "handlers": ["input", "change", "blur"], "style": [:]],
            ["op": "children", "id": 1, "ids": [2, 3, 4, 5]],
            ["op": "frame", "id": 4, "x": 24, "y": 240, "w": 200, "h": 44],
            ["op": "frame", "id": 5, "x": 24, "y": 300, "w": 300, "h": 44],
        ]))
        for (id, kind) in [(4, "time"), (5, "datetime-local")] {
            log.removeAll()
            let picker = try XCTUnwrap(p.controls.controls[UInt32(id)] as? BoundDatePicker), blur = id == 5 ? ["blur 5"] : []
            picker.locale = Locale(identifier: "en_US")
            try open(picker)
            try close(picker)
            XCTAssertEqual(log, blur, "closing \(kind) untouched writes nothing")
            XCTAssertTrue(picker.empty)
            log.removeAll()
            try open(picker)
            let shown = DateValue.format(kind, try XCTUnwrap(picker.emptyPicker).date)
            try tap(try button { $0["label"] as? String == "Done" })
            waitForPopover(picker, open: false)
            XCTAssertEqual(log, ["\(id) \(shown)"] + blur, "Done writes the \(kind) shown")
        }
    }

    /// Opened from code and VoiceOver, the calendar sends what UIKit's popover
    /// does: a hatch's targets hear `.editingDidBegin`, one `.valueChanged` as
    /// the person's act, and `.editingDidEnd`, and the field loses the focus it
    /// took. A focus handler that disables the field keeps it closed.
    func testAnEmptyDatesCalendarSendsWhatUIKitsDoes() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", Self.actions) }
        let session = ExactApp.shared.makeSession(label: "empty-date")
        let (p, window) = try emptyDates(scene, ["focus", "input", "change"], session: session)
        defer {
            (p.onFocus, p.onBlur, p.onControlValue) = (nil, nil, nil)
            session.destroy(); window.rootViewController?.dismiss(animated: false); window.isHidden = true
        }
        let picker = try XCTUnwrap(p.controls.controls[3] as? BoundDatePicker), tint = rgb(picker.tintColor, in: picker)
        // `Highlight`, a share of the tint above the field, which UIKit dims under the calendar.
        p.apply(wireBatch([["op": "style", "id": 3, "style": ["accent_color": ["sys": "@tint/0.2", "c": [[0, 122, 255, 51], [10, 132, 255, 51]]]]]]))
        let highlight = rgb(picker.tintColor, in: picker)
        var log: [String] = []
        for (event, name) in [(UIControl.Event.editingDidBegin, "began"), (.valueChanged, "changed"), (.editingDidEnd, "ended")] {
            picker.addAction(UIAction { _ in log.append(name) }, for: event)
        }
        p.onFocus = { log.append("focus \($0)") }
        p.onBlur = { log.append("blur \($0)") }
        p.onControlValue = { id, value, _, _ in
            log.append("\(id) \(value) \(session.marksAct ? "act" : "")")
            p.apply(wireBatch([["op": "props", "id": id, "set": ["value": value]]]))
        }
        XCTAssertTrue(picker.openEmpty())
        waitForPopover(picker, open: true)
        XCTAssertEqual(log, ["focus 3", "began"])
        let selection = try XCTUnwrap(picker.emptySelection), today = DateValue.format("date", picker.date)
        selection.setSelected(Calendar(identifier: .gregorian).dateComponents(in: DateValue.utc, from: picker.date), animated: false)
        picker.dateSelection(selection, didSelectDate: selection.selectedDate)
        XCTAssertEqual(picker.tintAdjustmentMode, .dimmed, "UIKit dims the picker under its calendar")
        XCTAssertEqual(rgb(picker.emptyCalendar?.tintColor, in: picker), highlight, "and the calendar keeps the field's accent undimmed after a choice")
        p.apply(wireBatch([["op": "style", "id": 3, "style": ["accent_color": [0, 128, 0, 255]]]]))
        XCTAssertEqual(rgb(picker.emptyCalendar?.tintColor, in: picker), [0, 128, 0, 255], "an accent written while it is open is the calendar's")
        p.apply(wireBatch([["op": "style", "id": 3, "style": [:]]]))
        XCTAssertEqual(rgb(picker.emptyCalendar?.tintColor, in: picker), tint, "and one taken away gives back the tint")
        picker.dismissEmptyPopover()
        waitForPopover(picker, open: false)
        XCTAssertEqual(log, ["focus 3", "began", "3 \(today) act", "changed", "blur 3", "ended"])

        log.removeAll()
        p.apply(wireBatch([["op": "props", "id": 3, "set": ["value": ""]]]))
        XCTAssertTrue(EmptyDateElement(standingFor: NSObject(), in: picker).accessibilityActivate(), "VoiceOver opens the same calendar")
        waitForPopover(picker, open: true)
        XCTAssertNil(picker.emptySelection?.selectedDate)
        picker.dismissEmptyPopover()
        waitForPopover(picker, open: false)
        XCTAssertEqual(log, ["focus 3", "began", "blur 3", "ended"])

        // Disabled or hidden as it opens, the calendar closes once it has opened.
        // Hidden, the field gives up its focus at once (CssVisibility.swift).
        for (take, give, heard) in [
            (["op": "props", "id": 3, "set": ["disabled": "true"]], ["op": "props", "id": 3, "clear": ["disabled"]], ["blur 3", "ended"]),
            (["op": "style", "id": 3, "style": ["visibility": "hidden"]], ["op": "style", "id": 3, "style": [:]], ["blur 3", "ended"]),
        ] as [([String: Any], [String: Any], [String])] {
            log.removeAll()
            XCTAssertTrue(picker.openEmpty())
            p.apply(wireBatch([take]))
            waitForPopover(picker, open: false)
            XCTAssertEqual(log, ["focus 3", "began"] + heard, "\(take)")
            p.apply(wireBatch([give]))
        }

        log.removeAll()
        p.onFocus = { _ in p.apply(wireBatch([["op": "props", "id": 3, "set": ["disabled": "true"]]])) }
        XCTAssertFalse(picker.openEmpty(), "a focus handler that disables the field keeps its calendar closed")
        XCTAssertNil(picker.emptyPopover)
        XCTAssertEqual(log, ["began", "blur 3", "ended"])
    }

    /// The calendar shows what an inline `UIDatePicker` with the same
    /// calendar, locale, bounds and date shows: both sides are read.
    func testAnEmptyDatesCalendarShowsWhatUIKitsInlinePickerShows() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", Self.actions) }
        let (p, window) = try emptyDates(scene, ["change"])
        defer { window.rootViewController?.dismiss(animated: false); window.isHidden = true }
        let picker = try XCTUnwrap(p.controls.controls[2] as? BoundDatePicker)
        // A field cleared from another month opens where a fresh UIKit picker given today does.
        p.apply(wireBatch([["op": "props", "id": 2, "set": ["value": "2020-01-15"]]]))
        p.apply(wireBatch([["op": "props", "id": 2, "set": ["value": ""]]]))
        func calendarView(in view: UIView) -> UICalendarView? {
            view as? UICalendarView ?? view.subviews.lazy.compactMap(calendarView).first
        }
        /// The words a calendar shows: its labels, not those of the months it keeps to each side. (UIKit's inline
        /// picker is shorter than a six-week month, which it clips.)
        func words(_ view: UIView, in calendar: UICalendarView) -> [String] {
            let frame = view.convert(view.bounds, to: calendar)
            guard !view.isHidden, view.alpha > 0, frame.maxX > 0, frame.minX < calendar.bounds.width else { return [] }
            return ((view as? UILabel)?.text.map { [$0] } ?? []) + view.subviews.flatMap { words($0, in: calendar) }
        }
        func month(_ view: UICalendarView) -> [Int?] {
            [view.visibleDateComponents.era, view.visibleDateComponents.year, view.visibleDateComponents.month]
        }
        // The device's locale, four locales a device may have, and hatch overrides of `calendar` and `timeZone`.
        let configs: [(locale: String?, calendar: Calendar?, zone: TimeZone?)] = [
            (nil, nil, DateValue.utc),
            ("en_US", nil, DateValue.utc),
            ("th_TH@calendar=buddhist", Locale(identifier: "th_TH@calendar=buddhist").calendar, DateValue.utc),
            ("en_GB", nil, DateValue.utc),
            ("en_GB@calendar=gregorian", Locale(identifier: "en_GB@calendar=gregorian").calendar, DateValue.utc),
            ("en_US", Calendar(identifier: .japanese), DateValue.utc),
            ("en_US", Calendar(identifier: .buddhist), DateValue.utc),
            (nil, Calendar(identifier: .japanese), DateValue.utc),
            ("en_US", nil, TimeZone(identifier: "America/Los_Angeles")),
            ("en_US", nil, TimeZone(identifier: "Asia/Tokyo")),
            ("en_US", nil, nil),
        ]
        for config in configs {
            for bounds in [[:], ["min": "2027-02-15", "max": "2027-03-10"], ["min": "2027-02-15"], ["max": "2025-06-30"]] {
                let row = "\(config.locale ?? "device") cal=\(String(describing: config.calendar?.identifier)) tz=\(config.zone?.identifier ?? "nil") \(bounds)"
                picker.locale = config.locale.map { Locale(identifier: $0) }
                picker.calendar = config.calendar
                picker.timeZone = config.zone
                p.apply(wireBatch([["op": "props", "id": 2, "set": bounds, "clear": ["min", "max"].filter { bounds[$0] == nil }]]))
                for attempt in 1...2 {
                    let today = try wallToday()
                    XCTAssertTrue(picker.openEmpty(), row)
                    waitForPopover(picker, open: true)
                    let plain = UIDatePicker()
                    defer { plain.removeFromSuperview(); picker.dismissEmptyPopover(); waitForPopover(picker, open: false) }
                    (plain.preferredDatePickerStyle, plain.datePickerMode, plain.timeZone) = (.inline, .date, picker.timeZone)
                    (plain.calendar, plain.locale) = (picker.calendar, picker.locale)
                    (plain.minimumDate, plain.maximumDate) = (picker.minimumDate, picker.maximumDate)
                    plain.date = today.date
                    window.addSubview(plain)
                    plain.layoutIfNeeded()
                    // If midnight passed as it opened, the two may show different months: the row once more, which cannot straddle another.
                    if attempt == 1, try wallToday().value != today.value { continue }
                    let theirs = try XCTUnwrap(calendarView(in: plain), row), ours = try XCTUnwrap(picker.emptyCalendar, row)
                    XCTAssertEqual(ours.calendar.identifier, theirs.calendar.identifier, row)
                    XCTAssertEqual(ours.calendar.firstWeekday, theirs.calendar.firstWeekday, row)
                    XCTAssertEqual(ours.locale.identifier, theirs.locale.identifier, row)
                    XCTAssertEqual(ours.timeZone, theirs.timeZone, row)
                    XCTAssertEqual(ours.availableDateRange, theirs.availableDateRange, row)
                    XCTAssertEqual(month(ours), month(theirs), row)
                    XCTAssertEqual(words(ours, in: ours).sorted(), words(theirs, in: theirs).sorted(), row)
                    break
                }
            }
        }
        picker.timeZone = DateValue.utc
        picker.calendar = nil
        picker.locale = Locale(identifier: "en_US")
        // Hatch timeZone also governs day selection/display for values straddling UTC midnight.
        let pacific = try XCTUnwrap(TimeZone(identifier: "America/Los_Angeles"))
        picker.timeZone = pacific
        p.apply(wireBatch([["op": "props", "id": 2, "set": ["value": ""], "clear": ["min", "max"]]]))
        XCTAssertTrue(picker.openEmpty())
        waitForPopover(picker, open: true)
        p.apply(wireBatch([["op": "props", "id": 2, "set": ["value": "2027-03-01"]]]))
        // 2027-03-01T00:00:00Z is 2027-02-28 16:00 PST, so the Pacific calendar highlights Feb 28.
        let selectedPacific = try XCTUnwrap(picker.emptySelection?.selectedDate)
        XCTAssertEqual([selectedPacific.year, selectedPacific.month, selectedPacific.day], [2027, 2, 28])
        picker.dismissEmptyPopover()
        waitForPopover(picker, open: false)
        picker.timeZone = DateValue.utc
        p.apply(wireBatch([["op": "props", "id": 2, "set": ["value": ""]]]))
        // UIKit's own picker throws for a `max` before `min`, and for a `min` after `.distantFuture`, where its unbounded
        // range ends. Exact's calendar offers `min` alone for the first, and for the second the days to the web's last.
        for (bounds, last) in [(["min": "2027-03-10", "max": "2027-02-15"], "2027-03-10"), (["min": "5000-01-01"], "275760-09-13")] {
            p.apply(wireBatch([["op": "props", "id": 2, "set": bounds, "clear": ["min", "max"].filter { bounds[$0] == nil }]]))
            XCTAssertTrue(picker.openEmpty())
            waitForPopover(picker, open: true)
            let days = DateInterval(start: try XCTUnwrap(picker.minimumDate), end: try XCTUnwrap(DateValue.parse("date", last)))
            XCTAssertEqual(picker.emptyCalendar?.availableDateRange, days, "\(bounds)")
            picker.dismissEmptyPopover()
            waitForPopover(picker, open: false)
        }
    }

    /// A time's or datetime's popover holds UIKit's picker as its compact one
    /// shows the value, with the field's calendar, locale, zone, bounds and
    /// accent, and a Done. Opened from code or VoiceOver and closed, it writes
    /// nothing. Done sends what UIKit's choice does, once, as the person's act:
    /// the time shown, the bounds' or the one the person turned to. Filled, a
    /// tap reaches UIKit's compact picker. With `max` before `min` a time's
    /// range wraps at midnight, and a datetime has no value for Done to take.
    func testAnEmptyTimesPopoverWritesOnlyWhatDoneConfirms() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", Self.actions) }
        for (kind, mode, style, value, turned) in [
            ("time", UIDatePicker.Mode.time, UIDatePickerStyle.wheels, "14:45", "06:15"),
            ("datetime-local", .dateAndTime, .inline, "2027-02-20T14:45", "2027-02-03T06:15"),
        ] {
            let session = ExactApp.shared.makeSession(label: "empty-\(kind)")
            let (p, window) = try emptyDates(scene, ["focus", "input", "change"], type: kind, session: session)
            defer {
                (p.onFocus, p.onBlur, p.onControlValue) = (nil, nil, nil)
                session.destroy(); window.rootViewController?.dismiss(animated: false); window.isHidden = true
            }
            let picker = try XCTUnwrap(p.controls.controls[3] as? BoundDatePicker)
            p.apply(wireBatch([["op": "style", "id": 3, "style": ["accent_color": [0, 128, 0, 255]]],
                               ["op": "props", "id": 3, "set": ["min": value, "max": value]]]))
            var log: [String] = []
            for (event, name) in [(UIControl.Event.editingDidBegin, "began"), (.valueChanged, "changed"), (.editingDidEnd, "ended")] {
                picker.addAction(UIAction { _ in log.append(name) }, for: event)
            }
            p.onFocus = { log.append("focus \($0)") }
            p.onBlur = { log.append("blur \($0)") }
            p.onControlValue = { id, value, input, change in
                XCTAssertTrue(input && change, "one input and one change")
                log.append("\(id) \(value) \(session.marksAct ? "act" : "")")
                p.apply(wireBatch([["op": "props", "id": id, "set": ["value": value]]]))
            }
            func done() throws {
                let item = try XCTUnwrap(picker.emptyPopover?.navigationItem.rightBarButtonItem)
                XCTAssertTrue(UIApplication.shared.sendAction(try XCTUnwrap(item.action), to: item.target, from: item, for: nil))
            }
            XCTAssertTrue(picker.openEmpty(), kind)
            waitForPopover(picker, open: true)
            let shown = try XCTUnwrap(picker.emptyPicker, kind)
            XCTAssertEqual(shown.datePickerMode, mode, kind)
            XCTAssertEqual(shown.preferredDatePickerStyle, style, kind)
            XCTAssertEqual(shown.calendar, picker.calendar, kind)
            XCTAssertEqual(shown.locale, picker.locale, kind)
            XCTAssertEqual(shown.timeZone, DateValue.utc, kind)
            XCTAssertEqual([shown.minimumDate, shown.maximumDate], [picker.minimumDate, picker.maximumDate], kind)
            XCTAssertEqual(DateValue.format(kind, shown.date), value, "\(kind) opens on the wall clock within its bounds")
            XCTAssertEqual(rgb(shown.tintColor, in: shown), [0, 128, 0, 255], "\(kind) draws in the field's accent")
            XCTAssertEqual(rgb(picker.emptyPopover?.shown.view.tintColor, in: shown), [0, 128, 0, 255], "and so does its Done")
            picker.dismissEmptyPopover()
            waitForPopover(picker, open: false)
            XCTAssertEqual(log, ["focus 3", "began", "blur 3", "ended"], "\(kind) closed untouched writes nothing")
            XCTAssertTrue(picker.empty)

            log.removeAll()
            XCTAssertTrue(EmptyDateElement(standingFor: NSObject(), in: picker).accessibilityActivate(), "VoiceOver opens the same popover")
            waitForPopover(picker, open: true)
            try done()
            waitForPopover(picker, open: false)
            XCTAssertEqual(log, ["focus 3", "began", "3 \(value) act", "changed", "blur 3", "ended"], kind)
            XCTAssertFalse(picker.empty)
            XCTAssertFalse(picker.openEmpty(), "a filled \(kind) opens UIKit's picker")
            let hit = try XCTUnwrap(picker.hitTest(CGPoint(x: picker.bounds.midX, y: picker.bounds.midY), with: nil))
            XCTAssertTrue(hit !== picker && hit.isDescendant(of: picker), "a tap lands on UIKit's own content")

            log.removeAll()
            p.apply(wireBatch([["op": "props", "id": 3, "set": ["value": ""], "clear": ["min", "max"]]]))
            XCTAssertTrue(picker.openEmpty())
            waitForPopover(picker, open: true)
            try XCTUnwrap(picker.emptyPicker).setDate(try XCTUnwrap(DateValue.parse(kind, turned)), animated: false)
            try done()
            waitForPopover(picker, open: false)
            XCTAssertEqual(log, ["focus 3", "began", "3 \(turned) act", "changed", "blur 3", "ended"], "\(kind): Done writes the time turned to")

            // With `max` before `min`, a time's range wraps at midnight, and a datetime has no value.
            log.removeAll()
            let reversed = kind == "time" ? ["min": "22:00", "max": "02:00"] : ["min": "2027-03-10T09:00", "max": "2027-02-15T09:00"]
            p.apply(wireBatch([["op": "props", "id": 3, "set": reversed.merging(["value": ""]) { $1 }]]))
            XCTAssertTrue(picker.openEmpty())
            waitForPopover(picker, open: true)
            let wheel = try XCTUnwrap(picker.emptyPicker), item = try XCTUnwrap(picker.emptyPopover?.navigationItem.rightBarButtonItem)
            func turn(_ to: String) throws -> Bool {
                wheel.setDate(try XCTUnwrap(DateValue.parse(kind, to)), animated: false)
                wheel.sendActions(for: .valueChanged)
                return item.isEnabled
            }
            if kind == "time" {
                XCTAssertTrue(item.isEnabled, "it opens in the range: \(DateValue.format(kind, wheel.date))")
                XCTAssertFalse(try turn("12:00"), "a time between `max` and `min` is outside it")
                XCTAssertTrue(try turn("23:30"))
                try done()
                waitForPopover(picker, open: false)
                XCTAssertEqual(log, ["focus 3", "began", "3 23:30 act", "changed", "blur 3", "ended"], "Done writes a time after `min`")
            } else {
                XCTAssertFalse(item.isEnabled, "Done is off")
                try done()
                picker.dismissEmptyPopover()
                waitForPopover(picker, open: false)
                XCTAssertEqual(log, ["focus 3", "began", "blur 3", "ended"], "and a datetime takes no value")
            }
        }
    }

    /// A time's or datetime's popover takes the field's bounds, which UIKit's
    /// inline picker throws on where they reach it in the wrong order: a `min`
    /// past `.distantFuture` and moved back, a range moved later while it is
    /// open, a `max` narrowed and widened again. A value the app writes moves
    /// it, after `.distantFuture` too, and the web's last day at noon, and Done
    /// on that value, to the minute, sends nothing, as on one a hatch's minute
    /// interval does not round. A `min` raised past it or a `max` lowered below
    /// it, by seconds within its minute, holds the picker on the bound, which
    /// Done sends to the second. A value the agent types moves it too, though
    /// the app does not write it back. Any other update keeps the time turned to.
    func testAnOpenTimesPopoverFollowsItsFieldsBoundsAndWrittenValue() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", Self.actions) }
        for (kind, far, earlier, later, turned, narrowed, widened, written, raised) in [
            ("datetime-local", "5000-01-01T09:00", ["2027-02-01T09:00", "2027-02-10T09:00"], ["2027-03-01T09:00", "2027-03-10T09:00"],
             "2027-03-15T09:00", "2027-02-10T09:00", "2027-04-10T09:00", "2027-03-20T14:00", "2027-03-20T14:00:30"),
            ("time", nil, ["10:00", "11:00"], ["12:00", "13:00"], "15:00", "14:00", "16:00", "14:30", "14:30:30"),
        ] as [(String, String?, [String], [String], String, String, String, String, String)] {
            let (p, window) = try emptyDates(scene, ["input", "change"], type: kind)
            defer { p.onControlValue = nil; window.rootViewController?.dismiss(animated: false); window.isHidden = true }
            var values: [String] = []
            p.onControlValue = { id, value, _, _ in
                values.append(value)
                p.apply(wireBatch([["op": "props", "id": id, "set": ["value": value]]]))
            }
            let picker = try XCTUnwrap(p.controls.controls[2] as? BoundDatePicker)
            func props(_ set: [String: String], clear: [String] = []) { p.apply(wireBatch([["op": "props", "id": 2, "set": set, "clear": clear]])) }
            func date(_ text: String) throws -> Date { try XCTUnwrap(DateValue.parse(kind, text)) }
            func shown() throws -> String { DateValue.format(kind, try XCTUnwrap(picker.emptyPicker, kind).date) }
            func bounds() throws -> [Date?] { let shown = try XCTUnwrap(picker.emptyPicker, kind); return [shown.minimumDate, shown.maximumDate] }
            func turn(_ text: String) throws {
                let shown = try XCTUnwrap(picker.emptyPicker, kind)
                shown.setDate(try date(text), animated: false)
                shown.sendActions(for: .valueChanged)
            }
            func done() throws {
                let item = try XCTUnwrap(picker.emptyPopover?.navigationItem.rightBarButtonItem, kind)
                XCTAssertTrue(UIApplication.shared.sendAction(try XCTUnwrap(item.action), to: item.target, from: item, for: nil))
                waitForPopover(picker, open: false)
            }
            if let far {
                props(["min": far])
                XCTAssertTrue(picker.openEmpty(), kind)
                waitForPopover(picker, open: true)
                XCTAssertEqual(try bounds(), [try date(far), Date(timeIntervalSince1970: 8.64e12)], "a \(kind) after UIKit's end runs to the web's last day")
                XCTAssertEqual(try shown(), far)
                props(["min": earlier[0], "max": earlier[1]])
                XCTAssertEqual(try bounds(), try earlier.map(date), "\(kind): a range moved back from after UIKit's end")
                XCTAssertEqual(try shown(), earlier[1])
                picker.dismissEmptyPopover()
                waitForPopover(picker, open: false)
            }
            props(["min": earlier[0], "max": earlier[1]])
            XCTAssertTrue(picker.openEmpty(), kind)
            waitForPopover(picker, open: true)
            props(["min": later[0], "max": later[1]])
            XCTAssertEqual(try bounds(), try later.map(date), "\(kind): a range moved later")
            XCTAssertEqual(try shown(), later[0])
            props([:], clear: ["min", "max"])
            try turn(turned)
            props(["max": narrowed])
            XCTAssertEqual(try shown(), narrowed, "\(kind): a narrowed `max` holds the time within it")
            props(["max": widened])
            XCTAssertEqual(try bounds()[1], try date(widened), "\(kind): a `max` widened again")
            XCTAssertEqual(try shown(), narrowed, "\(kind): and the time stays where the narrowing left it")
            props([:], clear: ["max"])
            try turn(turned)
            props(["placeholder": "When"])
            XCTAssertEqual(try shown(), turned, "\(kind): an update that writes no value keeps the time turned to")
            props(["value": "\(written):20"])
            let held = try shown()
            XCTAssertTrue(held.hasPrefix(written), "\(kind): a value the app writes is the one shown, to the minute: \(held)")
            XCTAssertFalse(picker.empty)
            try done()
            XCTAssertEqual(values, [], "\(kind): Done on the value the field holds is no change")

            props(["value": ""])
            XCTAssertTrue(picker.openEmpty(), kind)
            waitForPopover(picker, open: true)
            if let far {
                props(["value": far], clear: ["min", "max"])
                XCTAssertEqual(try shown(), far, "\(kind): a value after UIKit's end, with no `max`, is the one shown")
                props(["value": "275760-09-13T12:00"])
                XCTAssertEqual(try shown(), "275760-09-13T12:00", "\(kind): and one after the web's last day began")
                props(["value": written])
                XCTAssertEqual(try shown(), written, "\(kind): and one before it again")
                XCTAssertEqual(try bounds(), [.distantPast, .distantFuture], "\(kind): within UIKit's range")
            } else {
                props(["value": written])
            }
            props(["min": raised])
            XCTAssertEqual(try shown(), raised, "\(kind): a `min` raised past the value the app wrote")
            try done()
            XCTAssertEqual(values, [raised], "\(kind): Done sends the time shown, not the field's value it was held off")

            values.removeAll()
            props(["value": ""], clear: ["min"])
            XCTAssertTrue(picker.openEmpty(), kind)
            waitForPopover(picker, open: true)
            props(["value": "\(written):45"])
            props(["max": raised])
            XCTAssertEqual(try shown().prefix(written.count), Substring(written), "\(kind): a `max` lowered below the value the app wrote")
            try done()
            XCTAssertEqual(values, [raised], "\(kind): Done sends the `max`, to the second")

            values.removeAll()
            props(["value": ""], clear: ["max"])
            XCTAssertTrue(picker.openEmpty(), kind)
            waitForPopover(picker, open: true)
            try turn(turned)
            let writesBack = p.onControlValue
            p.onControlValue = { _, value, _, _ in values.append(value) }
            XCTAssertNil(p.controls.typeDate(picker, try XCTUnwrap(p.views[2]), written)["error"], kind)
            p.onControlValue = writesBack
            XCTAssertEqual(try shown(), written, "\(kind): a value the agent types, which the app does not write back, is the one shown")
            try done()
            XCTAssertEqual(values, [written], "\(kind): so Done on it is no change")

            values.removeAll()
            let unrounded = kind == "time" ? "09:07" : "2027-03-20T09:07"
            (picker.minuteInterval, picker.roundsToMinuteInterval) = (15, false)
            props(["value": ""])
            XCTAssertTrue(picker.openEmpty(), kind)
            waitForPopover(picker, open: true)
            props(["value": unrounded])
            XCTAssertEqual(DateValue.format(kind, picker.date), unrounded, "\(kind): a hatch's minute interval that does not round")
            XCTAssertEqual(try shown(), unrounded, "\(kind): nor does the popover's")
            try done()
            XCTAssertEqual(values, [], "\(kind): so Done on it is no change")
        }
    }

    /// The calendar shows the field's own day, which UIKit's `date` holds
    /// within the bounds: a `min` raised past a day the app wrote selects
    /// none, and the day UIKit's date was held on can be chosen. A hatch's
    /// bound within a day leaves that day to the calendar's range. With `max`
    /// before `min`, which admit no day, none is selected.
    func testAnEmptyDatesCalendarShowsTheFieldsDayNotUIKitsHeldDate() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", Self.actions) }
        let (p, window) = try emptyDates(scene, ["input", "change"])
        defer { p.onControlValue = nil; window.rootViewController?.dismiss(animated: false); window.isHidden = true }
        var values: [String] = []
        p.onControlValue = { id, value, _, _ in
            values.append(value)
            p.apply(wireBatch([["op": "props", "id": id, "set": ["value": value]]]))
        }
        let picker = try XCTUnwrap(p.controls.controls[2] as? BoundDatePicker)
        XCTAssertTrue(picker.openEmpty())
        waitForPopover(picker, open: true)
        let selection = try XCTUnwrap(picker.emptySelection), calendar = try XCTUnwrap(picker.emptyCalendar).calendar
        func day(_ text: String) throws -> DateComponents {
            calendar.dateComponents([.era, .year, .month, .day], from: try XCTUnwrap(DateValue.parse("date", text)))
        }
        func selected() -> String? { selection.selectedDate.flatMap(calendar.date(from:)).map { DateValue.format("date", $0) } }
        p.apply(wireBatch([["op": "props", "id": 2, "set": ["value": "2027-03-01"]]]))
        XCTAssertEqual(selected(), "2027-03-01")
        p.apply(wireBatch([["op": "props", "id": 2, "set": ["min": "2027-03-05"]]]))
        XCTAssertEqual(DateValue.format("date", picker.date), "2027-03-05", "UIKit holds its date within the bounds")
        XCTAssertNil(selected(), "the field's day is outside them")
        XCTAssertTrue(picker.dateSelection(selection, canSelectDate: try day("2027-03-05")))
        selection.setSelected(try day("2027-03-05"), animated: false)
        picker.dateSelection(selection, didSelectDate: selection.selectedDate)
        XCTAssertEqual(values, ["2027-03-05"], "the day UIKit's date was held on is a choice")
        XCTAssertEqual(selected(), "2027-03-05")
        // UIKit asks about a day at its start, which a hatch's `minimumDate` at noon is after.
        picker.minimumDate = try XCTUnwrap(DateValue.parse("datetime-local", "2027-03-07T12:00"))
        XCTAssertTrue(picker.dateSelection(selection, canSelectDate: try day("2027-03-07")), "a hatch's bound within a day leaves the day")
        p.apply(wireBatch([["op": "props", "id": 2, "set": ["min": "2027-03-10", "max": "2027-02-15", "value": "2027-03-10"]]]))
        XCTAssertNil(selected(), "with `max` before `min`, no day is the field's")
        picker.dismissEmptyPopover()
        waitForPopover(picker, open: false)
    }

    /// A focus handler that disables an empty datetime, makes it inert, hides
    /// it, gives it the author's look or replaces it keeps its popover closed
    /// and writes nothing; opened again, Done writes the time its bounds give.
    func testAFocusHandlerThatTakesAnEmptyTimeAwayKeepsItsPopoverClosed() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", Self.actions) }
        let bounds = ["min": "2026-11-12T09:30", "max": "2026-11-12T09:30"]
        for (row, take, give, value) in [
            ("disabled", ["op": "props", "id": 2, "set": ["disabled": "true"]], ["op": "props", "id": 2, "clear": ["disabled"]], "2026-11-12T09:30"),
            ("inert", ["op": "props", "id": 1, "set": ["inert": "true"]], ["op": "props", "id": 1, "clear": ["inert"]], "2026-11-12T09:30"),
            ("hidden", ["op": "style", "id": 2, "style": ["visibility": "hidden"]], ["op": "style", "id": 2, "style": [:]], "2026-11-12T09:30"),
            ("the author's look", ["op": "style", "id": 2, "style": ["appearance": "none"]], ["op": "style", "id": 2, "style": [:]], "2026-11-12T09:30"),
            ("another type", ["op": "props", "id": 2, "set": ["type": "time", "min": "09:30", "max": "09:30"]], [:], "09:30"),
        ] as [(String, [String: Any], [String: Any], String)] {
            let (p, window) = try emptyDates(scene, ["focus", "input", "change"], type: "datetime-local")
            defer { (p.onFocus, p.onControlValue) = (nil, nil); window.rootViewController?.dismiss(animated: false); window.isHidden = true }
            p.apply(wireBatch([["op": "props", "id": 2, "set": bounds]]))
            var values: [String] = []
            p.onControlValue = { id, value, _, _ in
                values.append(value)
                p.apply(wireBatch([["op": "props", "id": id, "set": ["value": value]]]))
            }
            let picker = try XCTUnwrap(p.controls.controls[2] as? BoundDatePicker)
            p.onFocus = { _ in p.apply(wireBatch([take])) }
            XCTAssertFalse(picker.openEmpty(), row)
            XCTAssertNil(picker.emptyPopover, row)
            XCTAssertEqual(values, [], row)
            p.onFocus = nil
            if !give.isEmpty { p.apply(wireBatch([give])) }
            let shown = try XCTUnwrap(p.controls.controls[2] as? BoundDatePicker)
            XCTAssertEqual(shown !== picker, row == "another type", row)
            XCTAssertTrue(shown.empty, row)
            XCTAssertTrue(shown.openEmpty(), row)
            waitForPopover(shown, open: true)
            let item = try XCTUnwrap(shown.emptyPopover?.navigationItem.rightBarButtonItem)
            XCTAssertTrue(UIApplication.shared.sendAction(try XCTUnwrap(item.action), to: item.target, from: item, for: nil))
            waitForPopover(shown, open: false)
            XCTAssertEqual(values, [value], "\(row): opened again, Done writes its bounds' time")
        }
    }

    /// What a hatch sets on a date picker (`minimumDate`, `maximumDate`, `isEnabled`) or another native
    /// control (`isEnabled`) survives a batch that writes none of it, here an ancestor's accent.
    /// The author's own `min`, `max` and `disabled` still replace it (LLP 1115: what the author writes wins).
    func testAHatchsBoundsAndEnabledStateSurviveAnAncestorsAccentAndYieldToTheAuthor() throws {
        let p = Presenter(), window = UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 400))
        defer { window.isHidden = true }
        p.viewport.frame = window.bounds; window.addSubview(p.viewport); window.makeKeyAndVisible()
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "control", "props": ["type": "date", "value": "2026-06-15"], "style": [:]],
            ["op": "create", "id": 3, "kind": "control", "props": ["type": "checkbox", "accessibilityRole": "switch", "checked": "true"], "style": [:]],
            ["op": "children", "id": 1, "ids": [2, 3]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 400, "h": 400],
            ["op": "frame", "id": 2, "x": 20, "y": 20, "w": 240, "h": 44],
            ["op": "frame", "id": 3, "x": 20, "y": 80, "w": 60, "h": 44],
        ]))
        let picker = try XCTUnwrap(p.controls.controls[2] as? BoundDatePicker)
        let toggle = try XCTUnwrap(p.controls.controls[3] as? UISwitch)
        let day = { (text: String) in try XCTUnwrap(DateValue.parse("date", text)) }
        picker.minimumDate = try day("2026-01-10")
        picker.maximumDate = try day("2026-12-20")
        picker.isEnabled = false
        toggle.isEnabled = false
        let orange: [String: Any] = ["accent_color": [255, 149, 0, 255]]
        p.apply(wireBatch([
            ["op": "style", "id": 1, "style": orange],
            ["op": "style", "id": 2, "style": orange],
            ["op": "style", "id": 3, "style": orange],
        ]))
        XCTAssertEqual(picker.minimumDate, try day("2026-01-10"))
        XCTAssertEqual(picker.maximumDate, try day("2026-12-20"))
        XCTAssertFalse(picker.isEnabled)
        XCTAssertFalse(toggle.isEnabled)
        p.apply(wireBatch([
            ["op": "props", "id": 2, "set": ["min": "2026-03-01", "disabled": "true"]],
            ["op": "props", "id": 3, "set": ["disabled": "false"]],
        ]))
        XCTAssertEqual(picker.minimumDate, try day("2026-03-01"), "an authored minimum replaces the hatch's")
        XCTAssertEqual(picker.maximumDate, try day("2026-12-20"), "and leaves the maximum, which it did not write")
        XCTAssertTrue(toggle.isEnabled, "an explicit `disabled=false` overrides the hatch's disabled state")
        p.apply(wireBatch([["op": "props", "id": 2, "set": ["max": "2026-06-30"], "clear": ["min", "disabled"]]]))
        XCTAssertNil(picker.minimumDate, "removing the authored minimum clears it")
        XCTAssertEqual(picker.maximumDate, try day("2026-06-30"))
        XCTAssertTrue(picker.isEnabled, "the author's change to `disabled` decides it again")
    }

    /// Changing a date, time, or datetime-local input's bound `value` from empty or
    /// another value remeasures the picker to the same width as a fresh build of that value.
    func testProgrammaticDateTimeAndDatetimeValueChangesRemeasureToFreshWidth() throws {
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 400))
        defer { window.isHidden = true }
        window.makeKeyAndVisible()

        func freshSize(kind: String, value: String) throws -> CGSize {
            let p = Presenter()
            p.viewport.frame = window.bounds
            window.addSubview(p.viewport)
            defer { p.viewport.removeFromSuperview() }
            var reported: CGSize?
            p.onIntrinsic = { sizes in
                for (id, size) in sizes where id == 2 { reported = size }
            }
            p.apply(wireBatch([
                ["op": "create", "id": 1, "kind": "view"],
                ["op": "create", "id": 2, "kind": "control", "props": ["type": kind, "value": value], "style": [:]],
                ["op": "children", "id": 1, "ids": [2]], ["op": "roots", "ids": [1]],
                ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 400, "h": 400],
                ["op": "frame", "id": 2, "x": 20, "y": 20, "w": 240, "h": 44],
            ]))
            window.layoutIfNeeded()
            p.controls.reportMeasured()
            return try XCTUnwrap(reported, "fresh \(kind) \(value) reports an intrinsic size")
        }

        let cases: [(String, String, String)] = [
            ("date", "", "2026-12-06"),
            ("date", "", "2026-09-28"),
            ("date", "2026-12-10", "2026-12-06"),
            ("date", "2026-05-01", "2026-09-28"),
            ("time", "", "01:05"),
            ("time", "12:55", "01:05"),
            ("time", "01:05", "12:55"),
            ("datetime-local", "", "2026-12-06T01:05"),
            ("datetime-local", "2026-09-28T12:55", "2026-05-01T01:05"),
        ]
        XCTAssertNotEqual(
            try freshSize(kind: "date", value: "2026-12-06").width,
            try freshSize(kind: "date", value: "2026-09-28").width,
            "narrow and wide dates must measure distinctly so empty->value exercises a width change on any calendar day"
        )
        for (kind, initial, next) in cases {
            let expected = try freshSize(kind: kind, value: next)
            let p = Presenter()
            p.viewport.frame = window.bounds
            window.addSubview(p.viewport)
            defer { p.viewport.removeFromSuperview() }
            var reported: CGSize?
            p.onIntrinsic = { sizes in
                for (id, size) in sizes where id == 2 { reported = size }
            }
            p.apply(wireBatch([
                ["op": "create", "id": 1, "kind": "view"],
                ["op": "create", "id": 2, "kind": "control", "props": ["type": kind, "value": initial], "style": [:]],
                ["op": "children", "id": 1, "ids": [2]], ["op": "roots", "ids": [1]],
                ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 400, "h": 400],
                ["op": "frame", "id": 2, "x": 20, "y": 20, "w": 240, "h": 44],
            ]))
            window.layoutIfNeeded()
            p.controls.reportMeasured()
            let picker = try XCTUnwrap(p.controls.controls[2] as? BoundDatePicker)

            p.apply(wireBatch([["op": "props", "id": 2, "set": ["value": next]]]))
            window.layoutIfNeeded()
            p.controls.reportMeasured()

            XCTAssertEqual(reported, expected, "\(kind): \(initial) -> \(next) reported size must match fresh build")
            XCTAssertEqual(picker.frame.size, expected, "\(kind): \(initial) -> \(next) picker frame must match fresh build")
        }

        // A user pick whose action leaves `value` unwritten also remeasures immediately.
        let expectedPick = try freshSize(kind: "date", value: "2026-12-06")
        let p = Presenter()
        p.viewport.frame = window.bounds
        window.addSubview(p.viewport)
        defer { p.viewport.removeFromSuperview() }
        var reported: CGSize?
        p.onIntrinsic = { sizes in
            for (id, size) in sizes where id == 2 { reported = size }
        }
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "control", "props": ["type": "date", "value": "2026-09-28"], "handlers": ["input", "change"], "style": [:]],
            ["op": "children", "id": 1, "ids": [2]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 400, "h": 400],
            ["op": "frame", "id": 2, "x": 20, "y": 20, "w": 240, "h": 44],
        ]))
        window.layoutIfNeeded()
        p.controls.reportMeasured()
        let picker = try XCTUnwrap(p.controls.controls[2] as? BoundDatePicker)
        picker.setDate(try XCTUnwrap(DateValue.parse("date", "2026-12-06")), animated: false)
        p.controls.dateChanged(picker)
        p.controls.reportMeasured()
        XCTAssertEqual(reported, expectedPick, "dateChanged without a bound rewrite must still remeasure")
        XCTAssertEqual(picker.frame.size, expectedPick, "dateChanged without a bound rewrite must resize picker frame")
    }
}
#endif
